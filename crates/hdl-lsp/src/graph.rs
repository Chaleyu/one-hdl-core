//! Data-only project contract. A report never authorizes edits or executes list options.
use hdl_core::Workspace;
use hdl_verilog::Verilog;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    path::{Path, PathBuf},
};
use tower_lsp::lsp_types::{Location, Range, Url};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Query {
    pub root_uri: Url,
    pub input: Option<Input>,
    #[serde(default)]
    pub changed: Vec<Url>,
}

pub use hdl_tools::{ProjectInput as Input, Unit};
pub type Disk = BTreeMap<Url, (String, std::sync::Arc<hdl_core::Document<Verilog>>)>;

pub fn relative(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace(std::path::MAIN_SEPARATOR, "/")
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Edge {
    source: Url,
    kind: &'static str,
    name: String,
    owner: Option<String>,
    range: Range,
    candidates: Vec<Location>,
    state: &'static str,
}

pub fn include_paths<'a>(
    root: &'a Path,
    dirs: &'a [String],
    from: &Path,
    name: &'a str,
) -> impl Iterator<Item = PathBuf> + 'a {
    from.parent()
        .map(Path::to_owned)
        .into_iter()
        .chain(dirs.iter().map(move |d| root.join(d)))
        .filter_map(move |dir| {
            let mut path = dir;
            for c in Path::new(name).components() {
                match c {
                    std::path::Component::Normal(x) => path.push(x),
                    std::path::Component::CurDir => {}
                    std::path::Component::ParentDir if path != root => {
                        path.pop();
                    }
                    _ => return None,
                }
            }
            Some(path)
        })
}

fn include(
    root: &Path,
    paths: &BTreeMap<PathBuf, Url>,
    dirs: &[String],
    from: &Path,
    name: &str,
) -> Vec<Location> {
    let mut seen = BTreeSet::new();
    include_paths(root, dirs, from, name)
        .filter_map(|path| paths.get(&path))
        .filter(|uri| seen.insert(*uri))
        .map(|uri| Location::new(uri.clone(), Range::default()))
        .collect()
}

// Iterative traversal also handles large cyclic designs without consuming the call stack.
fn closure<T: Ord + Clone>(
    links: &BTreeMap<T, BTreeSet<T>>,
    seeds: impl IntoIterator<Item = T>,
) -> BTreeSet<T> {
    let mut pending = VecDeque::from_iter(seeds);
    let mut result = BTreeSet::new();
    while let Some(id) = pending.pop_front() {
        if result.insert(id.clone()) {
            if let Some(next) = links.get(&id) {
                pending.extend(next.iter().cloned());
            }
        }
    }
    result
}

fn bench(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.contains("testbench")
        || name.starts_with("tb_")
        || name.starts_with("test_")
        || name.ends_with("_tb")
        || name.ends_with("_test")
}

// One shortest witness per (changed file, test file). Bound serialized paths and
// traversal work on highly connected projects. Never interpret clipping as coverage.
fn test_impact(
    reverse: &BTreeMap<Url, BTreeSet<Url>>,
    changes: &[Url],
    tests: &BTreeMap<Url, Vec<String>>,
    mut reasons: BTreeSet<&str>,
) -> Value {
    let mut matches = vec![];
    let mut budget = 100_000usize;
    let mut remaining = 8192usize;
    'changes: for seed in changes.iter().collect::<BTreeSet<_>>() {
        let mut parents = BTreeMap::from([(seed, None)]);
        let mut queue = VecDeque::from([seed]);
        while let Some(uri) = queue.pop_front() {
            if let Some(names) = tests.get(uri) {
                for name in names {
                    let mut path = vec![uri];
                    let mut node = uri;
                    while let Some(parent) = parents[node] {
                        path.push(parent);
                        node = parent;
                    }
                    if path.len() > remaining {
                        reasons.insert("impact-limit");
                        break 'changes;
                    }
                    remaining -= path.len();
                    path.reverse();
                    matches.push(json!({"test":name,"uri":uri,"path":path}));
                }
            }
            for next in reverse.get(uri).into_iter().flatten() {
                if budget == 0 {
                    reasons.insert("impact-limit");
                    break 'changes;
                }
                budget -= 1;
                if let std::collections::btree_map::Entry::Vacant(entry) = parents.entry(next) {
                    entry.insert(Some(uri));
                    queue.push_back(next);
                }
            }
        }
    }
    json!({"matches":matches,"broaden":!reasons.is_empty(),"reasons":reasons})
}

// Keep candidate lists across reports. Rebind only invalidated names and their
// callers. Fold the lightweight per-file facts afresh for each serialized report.
#[derive(Default)]
pub struct Cache {
    configuration: Vec<u8>,
    symbols: BTreeMap<String, Vec<Location>>,
    bindings: BTreeMap<(Url, String), Vec<Location>>,
    reverse: BTreeMap<Url, BTreeSet<Url>>,
}

impl Cache {
    fn invalidate(
        &mut self,
        configuration: Vec<u8>,
        symbols: BTreeMap<String, Vec<Location>>,
        index: &Workspace<Verilog>,
    ) {
        if self.configuration != configuration {
            self.bindings.clear();
            self.configuration = configuration;
        } else {
            self.bindings.retain(|(uri, name), _| {
                self.symbols.get(name) == symbols.get(name)
                    && index
                        .callers
                        .get(name)
                        .is_some_and(|files| files.contains(uri))
            });
        }
        self.symbols = symbols;
    }
}

#[derive(Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Identity {
    #[serde(skip)]
    pub(super) config: Vec<u8>,
    pub input_digest: String,
    pub snapshot_digest: String,
    pub open_versions: BTreeMap<Url, i32>,
    pub source_digests: BTreeMap<String, String>,
}

pub(super) fn configuration(input: &Input) -> Vec<u8> {
    let units: Vec<_> = input
        .sources
        .iter()
        .map(|s| (&s.path, &s.language, &s.library))
        .collect();
    let mut config = serde_json::to_vec(&(
        &input.target,
        &input.top,
        units,
        &input.include_dirs,
        &input.defines,
    ))
    .unwrap();
    let libraries: Vec<_> = input
        .sources
        .iter()
        .enumerate()
        .filter_map(|(i, s)| s.library_file.then_some(i))
        .collect();
    if !libraries.is_empty() {
        config.extend(serde_json::to_vec(&libraries).unwrap());
    }
    config
}

// Preserve the v1 disk identity. The second hash uses the exact editor bytes.
pub fn identity(root: &Path, input: &Input, index: &Workspace<Verilog>, disk: &Disk) -> Identity {
    let config = configuration(input);
    let mut hash = Sha256::new();
    hash.update(&config);
    let mut live = hash.clone();
    let mut source_digests = BTreeMap::new();
    let mut open_versions = BTreeMap::new();
    for unit in &input.sources {
        let Ok(uri) = Url::from_file_path(root.join(&unit.path)) else {
            continue;
        };
        let Some(doc) = index.docs.get(&uri) else {
            continue;
        };
        if let Some((sha, saved)) = disk.get(&uri) {
            source_digests.insert(unit.path.clone(), sha.clone());
            hash.update(sha);
            if std::sync::Arc::ptr_eq(doc, saved) {
                live.update(sha);
                continue;
            }
        } else {
            hash.update("missing");
        }
        live.update(format!("{:x}", Sha256::digest(doc.source().text())));
        open_versions.insert(uri, doc.version());
    }
    Identity {
        config,
        input_digest: format!("{:x}", hash.finalize()),
        snapshot_digest: format!("{:x}", live.finalize()),
        open_versions,
        source_digests,
    }
}

pub fn report(
    root: &Path,
    input: &Input,
    index: &Workspace<Verilog>,
    changed: Vec<Url>,
    disk: &Disk,
    cache: &mut Cache,
) -> Value {
    let mut issues = input.issues.clone();
    let mut paths = BTreeMap::new();
    let mut tests = BTreeMap::<Url, Vec<String>>::new();
    let mut reasons = BTreeSet::new();
    let mut packages: BTreeMap<String, Vec<Location>> = BTreeMap::new();
    let mut declarations = vec![];
    let identity = identity(root, input, index, disk);
    let mut symbols = BTreeMap::<String, Vec<Location>>::new();
    for unit in &input.sources {
        let path = root.join(&unit.path);
        let Ok(uri) = Url::from_file_path(&path) else {
            continue;
        };
        let Some(doc) = index.docs.get(&uri) else {
            issues.push(format!("Unindexed {}", unit.path));
            continue;
        };
        let test_file = path.file_stem().and_then(|s| s.to_str()).is_some_and(bench)
            || unit.path.split('/').any(|part| {
                matches!(
                    part.to_ascii_lowercase().as_str(),
                    "tb" | "testbench" | "testbenches"
                )
            });
        let text = doc.source().text();
        if [
            "uvm_",
            "run_test",
            "type_id::",
            "set_type_override",
            "set_inst_override",
        ]
        .iter()
        .any(|word| text.contains(word))
        {
            reasons.insert("dynamic-uvm");
        }
        if ["`ifdef", "`ifndef", "`elsif", "`define"]
            .iter()
            .any(|word| text.contains(word))
        {
            reasons.insert("preprocessor");
        }
        paths.insert(path, uri.clone());
        if doc.source().has_errors() {
            issues.push(format!("Syntax errors in {}", unit.path));
        }
        for (name, range) in &doc.analysis.packages {
            packages
                .entry(name.clone())
                .or_default()
                .push(Location::new(uri.clone(), *range));
            declarations.push(json!({"uri":uri,"kind":"package","name":name,"selection":range,"library":unit.library}));
        }
        for m in &doc.analysis.modules {
            if m.kind == "module"
                && (test_file
                    || bench(&m.name)
                    || (input.target == "simulation" && input.top.as_ref() == Some(&m.name)))
            {
                tests.entry(uri.clone()).or_default().push(m.name.clone());
            }
            symbols
                .entry(m.name.clone())
                .or_default()
                .push(Location::new(uri.clone(), m.selection));
            declarations.push(json!({"uri":uri,"kind":m.kind,"name":m.name,"selection":m.selection,"library":unit.library,"ports":m.ports,"parameters":m.parameters}));
        }
    }
    cache.invalidate(identity.config, symbols, index);
    let mut reverse: BTreeMap<Url, BTreeSet<Url>> = BTreeMap::new();
    let mut edges = vec![];
    let mut routes = BTreeMap::<String, BTreeSet<String>>::new();
    let members = paths.values().cloned().collect::<BTreeSet<_>>();
    for (path, uri) in &paths {
        let doc = &index.docs[uri];
        let mut add = |kind,
                       name: &str,
                       owner: Option<String>,
                       range: Range,
                       mut candidates: Vec<Location>| {
            candidates.retain(|item| members.contains(&item.uri));
            let state = match candidates.len() {
                0 => "unresolved",
                1 => "resolved",
                _ => "ambiguous",
            };
            if state != "resolved" {
                issues.push(format!("{state} {kind} {name} in {}", relative(root, path)));
            }
            for to in &candidates {
                reverse
                    .entry(to.uri.clone())
                    .or_default()
                    .insert(uri.clone());
                if candidates.len() == 1 {
                    let (from, key) = match &owner {
                        Some(module) => {
                            (format!("m:{uri}#{module}"), format!("m:{}#{name}", to.uri))
                        }
                        None => (format!("f:{uri}"), format!("f:{}", to.uri)),
                    };
                    if kind != "import" || uri != &to.uri {
                        routes.entry(from).or_default().insert(key);
                    }
                }
            }
            edges.push(Edge {
                source: uri.clone(),
                kind,
                name: name.into(),
                owner,
                range,
                candidates,
                state,
            });
        };
        for m in &doc.analysis.modules {
            for i in &m.instances {
                add(
                    "instance",
                    &i.target,
                    Some(m.name.clone()),
                    i.target_range,
                    cache
                        .bindings
                        .entry((uri.clone(), i.target.clone()))
                        .or_insert_with(|| index.candidates(uri, &i.target))
                        .clone(),
                );
            }
        }
        for (kind, name, range) in &doc.analysis.dependencies {
            let candidates = if *kind == "import" {
                packages.get(name).cloned().unwrap_or_default()
            } else {
                include(root, &paths, &input.include_dirs, path, name)
            };
            add(kind, name, None, *range, candidates);
        }
    }
    // Remove leaves until only cycles and their predecessors remain.
    let mut counts = BTreeMap::new();
    let mut parents: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (key, next) in &routes {
        counts.entry(key.as_str()).or_insert(next.len());
        for n in next {
            parents.entry(n).or_default().push(key);
        }
    }
    let mut leaves = parents
        .keys()
        .copied()
        .filter(|k| !counts.contains_key(k))
        .collect::<Vec<_>>();
    while let Some(leaf) = leaves.pop() {
        for parent in parents.get(leaf).into_iter().flatten() {
            if let Some(count) = counts.get_mut(parent) {
                *count -= 1;
                if *count == 0 {
                    leaves.push(parent);
                }
            }
        }
    }
    let cyclic = counts.values().any(|n| *n > 0);
    if cyclic {
        issues.push("Dependency cycle".into());
    }
    if let Some(top) = &input.top {
        if declarations
            .iter()
            .filter(|d| d["kind"] == "module" && d["name"] == *top)
            .count()
            != 1
        {
            issues.push(format!("Top is missing or ambiguous: {top}"));
        }
    }
    // Include previous callers when a changed file was deleted or renamed.
    if !issues.is_empty() {
        reasons.insert("partial-graph");
    }
    if changed.iter().any(|uri| !members.contains(uri)) {
        reasons.insert("unindexed-change");
    }
    let impact = test_impact(&reverse, &changed, &tests, reasons);
    // Candidates refer to source tokens, never to an edit or a compiler authorization.
    let references = edges
        .iter()
        .filter(|e| e.kind == "instance")
        .map(|e| {
            json!({
                "uri":e.source,"name":e.name,"range":e.range,"state":e.state,"targets":e.candidates
            })
        })
        .collect::<Vec<_>>();
    let mut affected = closure(&cache.reverse, changed.iter().cloned());
    affected.extend(closure(&reverse, changed));
    affected.retain(|uri| members.contains(uri));
    cache.reverse = reverse;
    json!({"schema":crate::PROJECT_SCHEMA,"revision":input.revision,"rootUri":Url::from_file_path(root).unwrap(),
        "target":input.target,"top":input.top,"sources":input.sources,"includeDirs":input.include_dirs,
        "defines":input.defines,"openVersions":identity.open_versions,"inputDigest":identity.input_digest,"snapshotDigest":identity.snapshot_digest,
        "completeness":if issues.is_empty(){"complete"}else{"partial"},"issues":issues,
        "sourceDigests":identity.source_digests,"referenceCandidates":references,"testImpact":impact,
        "declarations":declarations,"edges":edges,"cyclic":cyclic,"affected":affected})
}
