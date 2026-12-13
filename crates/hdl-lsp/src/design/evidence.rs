//! Explicit read-only comparison. Never replace native symbols or authorize edits.
use super::*;
use crate::tools;
use hdl_tools::{
    evidence::{
        self,
        slang::{Facts, Site},
    },
    Status,
};
use serde_json::{json, Value};
use std::collections::BTreeSet;

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct Request {
    root_uri: Url,
    xpr: Option<PathBuf>,
    target: Option<String>,
    #[serde(default)]
    defines: Vec<String>,
    #[serde(default)]
    single_unit: bool,
    input_digest: String,
    snapshot_digest: String,
    tool: Tool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Evidence {
    schema: u32,
    pub status: &'static str,
    coverage: &'static str,
    root_uri: Url,
    input_digest: String,
    snapshot_digest: String,
    open_versions: BTreeMap<Url, i32>,
    project: ProjectInput,
    analysis_issues: Vec<String>,
    source_uris: Vec<Url>,
    single_unit: bool,
    version: Option<String>,
    dependencies: BTreeSet<String>,
    compiler: hdl_tools::Report,
    import_error: Option<String>,
    #[serde(flatten)]
    comparison: Comparison,
}

#[derive(Serialize, Default)]
struct Comparison {
    matched: usize,
    mismatched: usize,
    skipped: usize,
    truncated: bool,
    limitations: BTreeMap<&'static str, usize>,
    checks: Vec<Value>,
}

impl Comparison {
    fn record(
        &mut self,
        kind: &str,
        key: Value,
        core: Value,
        compiler: Value,
        equal: Option<bool>,
    ) {
        let status = match equal {
            Some(true) => {
                self.matched += 1;
                "matched"
            }
            Some(false) => {
                self.mismatched += 1;
                "mismatch"
            }
            None => {
                self.skipped += 1;
                "unknown"
            }
        };
        if self.checks.len() >= 20_000 {
            self.truncated = true;
        } else {
            self.checks.push(
                json!({"kind":kind,"key":key,"core":core,"compiler":compiler,"status":status}),
            );
        }
    }
    fn instances(&mut self, r: &Report, facts: &Facts, positions: &Positions<'_>) {
        let elab = &r.interfaces.elaboration;
        let mut native = BTreeMap::new();
        for inst in &elab.instances {
            let n = &r.hierarchy.nodes[inst.node];
            if Family::source(Path::new(&r.input.sources[n.source].path)) == Some(Family::Verilog) {
                native
                    .entry(&inst.path)
                    .and_modify(|entry| *entry = None)
                    .or_insert(Some(inst));
            }
        }
        for (reason, n) in [
            ("unresolvedSlangReferences", facts.unresolved),
            ("unsupportedHierarchy", facts.skipped),
            ("elaborationIssues", elab.issues.len()),
        ] {
            if n > 0 {
                self.limitations.insert(reason, n);
                self.skipped += n;
            }
        }
        let complete = elab.issues.is_empty() && facts.skipped == 0 && r.completeness == "complete";
        for (path, external) in &facts.instances {
            let candidate = native.remove(path);
            let Some(Some(inst)) = candidate else {
                self.record(
                    "instance",
                    json!(path),
                    Value::Null,
                    json!(external.module),
                    (complete && candidate.is_none()).then_some(false),
                );
                continue;
            };
            let node = &r.hierarchy.nodes[inst.node];
            let location = external.definition.as_ref().and_then(|s| positions.get(s));
            let binding = if node.name != external.module {
                Some(false)
            } else {
                location.map(|p| p == (node.source, node.selection.start))
            };
            self.record("instance",json!(path),json!({"module":node.name,"node":inst.node,"source":node.source,"position":node.selection.start}),
                json!({"module":external.module,"definition":location}),binding);
            if binding != Some(true) {
                continue;
            }
            for (name, value) in &external.values {
                let local = inst.values.get(name);
                self.record(
                    "parameter",
                    json!([path, name]),
                    json!(local),
                    json!(value),
                    local.zip(value.as_ref()).map(|(l, v)| l == v),
                );
            }
            for (name, ty) in &external.types {
                let local = inst.types.get(name);
                let equal = local.zip(ty.as_ref()).and_then(|(l, v)| {
                    if l.bits != v.bits || l.unpacked != v.unpacked {
                        Some(false)
                    } else {
                        v.signed.map(|signed| l.signed == signed)
                    }
                });
                self.record("type", json!([path, name]), json!(local), json!(ty), equal);
            }
            for (name, ty) in &inst.types {
                if !external.types.contains_key(name) {
                    self.record("type", json!([path, name]), json!(ty), Value::Null, None);
                }
            }
        }
        for (path, inst) in native {
            self.record(
                "instance",
                json!(path),
                json!(inst.map(|i| i.node)),
                Value::Null,
                (complete && inst.is_some()).then_some(false),
            );
        }
    }
    fn symbols(&mut self, r: &Report, facts: &Facts, positions: &Positions<'_>) {
        let model = &r.semantics;
        let mut declarations = BTreeMap::new();
        for s in &model.symbols {
            declarations
                .entry((model.scopes[s.scope].source, s.range.start))
                .and_modify(|item| *item = None)
                .or_insert(Some(s));
        }
        let mut references = BTreeMap::new();
        // Different macro arguments can share the same original source span.
        for s in &model.references {
            references
                .entry((
                    (model.scopes[s.scope].source, s.range.start),
                    s.name.as_str(),
                ))
                .and_modify(|item| *item = None)
                .or_insert(Some(s));
        }
        for s in &facts.symbols {
            let Some(location) = positions.get(&s.declaration) else {
                self.skipped += 1;
                *self.limitations.entry("unmappedSource").or_default() += 1;
                continue;
            };
            let symbol = declarations.get(&location).copied().flatten();
            if let Some(site) = &s.reference {
                let at = positions.get(site);
                let reference =
                    at.and_then(|a| references.get(&(a, s.name.as_str())).copied().flatten());
                let resolved =
                    reference.filter(|a| a.state == "resolved" && a.candidates.len() == 1);
                self.record(
                    "binding",
                    json!([s.name, at]),
                    json!(reference.map(|a| &a.candidates)),
                    json!({"declaration":location,"symbol":symbol.map(|a|a.id)}),
                    resolved
                        .zip(symbol)
                        .map(|(a, b)| a.candidates[0] == b.id && b.name == s.name),
                );
            } else {
                let equal = symbol.map(|a| {
                    a.name == s.name
                        && (a.kind == s.kind
                            || matches!(
                                (s.kind, a.kind.as_str()),
                                ("signal", "port") | ("parameter", "iterator")
                            ))
                });
                self.record(
                    "symbol",
                    json!(location),
                    json!(symbol.map(|a| (a.id, &a.name, &a.kind))),
                    json!([s.name, s.kind]),
                    equal,
                );
            }
        }
    }
    fn units(&mut self, r: &Report, tool: Tool, units: &[evidence::UnitName]) {
        let normalize = |s: &str| {
            if tool == Tool::Ghdl {
                s.to_ascii_lowercase()
            } else {
                s.to_string()
            }
        };
        let mut native = BTreeMap::new();
        for (id, n) in r.hierarchy.nodes.iter().enumerate() {
            let unit = &r.input.sources[n.source];
            if Family::source(Path::new(&unit.path)) != Some(tool.family())
                || !matches!(n.kind, "entity" | "architecture" | "package")
            {
                continue;
            }
            let library = if tool == Tool::Bsc {
                "work"
            } else {
                unit.library_name()
            };
            native
                .entry((
                    normalize(library),
                    n.kind.to_string(),
                    normalize(&n.name),
                    n.owner.as_deref().map(normalize),
                ))
                .or_insert_with(Vec::new)
                .push(id);
        }
        for u in units {
            let key = (
                normalize(&u.library),
                u.kind.clone(),
                normalize(&u.name),
                u.owner.as_deref().map(normalize),
            );
            let ids = native.remove(&key).unwrap_or_default();
            self.record(
                "unit",
                json!(key),
                json!(ids),
                json!(true),
                match ids.len() {
                    0 if self.limitations.contains_key("analysisIssues") => None,
                    0 => Some(false),
                    1 => Some(true),
                    _ => None,
                },
            );
        }
        for (key, ids) in native {
            self.record(
                "unit",
                json!(key),
                json!(ids),
                json!(false),
                (!units.is_empty()).then_some(false),
            );
        }
    }
}

// Slang uses one-based byte coordinates. Its importer already removed the base.
pub(super) struct Positions<'a>(BTreeMap<&'a str, (usize, Vec<&'a str>)>);
impl Positions<'_> {
    pub(super) fn get(&self, site: &Site) -> Option<(usize, Position)> {
        let (id, lines) = self.0.get(site.file.as_str())?;
        let prefix = lines.get(site.line as usize)?.get(..site.column as usize)?;
        Some((
            *id,
            Position::new(site.line, prefix.encode_utf16().count() as u32),
        ))
    }
}

pub(super) struct Collection<'a> {
    pub compiler: hdl_tools::Report,
    pub capture: evidence::Capture,
    pub positions: Positions<'a>,
    project: ProjectInput,
    single_unit: bool,
    pub analysis_issues: Vec<String>,
}

impl Report {
    pub fn check_snapshot(&self, after: &Self) -> io::Result<()> {
        if self.input_digest != after.input_digest
            || self.snapshot_digest != after.snapshot_digest
            || self.open_versions != after.open_versions
            || self.input != after.input
            || self.root_uri != after.root_uri
            || self.xpr != after.xpr
        {
            return Err(invalid(
                "Design changed during compiler evidence collection",
            ));
        }
        Ok(())
    }

    pub(super) async fn collect_compiler(&self, tool: Tool) -> io::Result<Collection<'_>> {
        let mut project = self.input.for_family(tool.family());
        if tool == Tool::Bsc {
            project.defines.clone_from(&self.bsv_defines);
        }
        let mut files = BTreeMap::new();
        let mut sources = vec![];
        for (id, u) in self.input.sources.iter().enumerate() {
            if Family::source(Path::new(&u.path)) != Some(tool.family()) {
                continue;
            }
            files.insert(u.path.as_str(), (id, self.files[id].lines().collect()));
            sources.push(hdl_tools::Source {
                path: u.path.clone().into(),
                text: self.files[id].clone(),
            });
        }
        // Keep configuration errors blocking. Parser recovery belongs to the
        // affected source, and must not suppress independent compiler results.
        let mut analysis_issues = vec![];
        project.issues = project
            .issues
            .into_iter()
            .enumerate()
            .filter_map(|(i, msg)| {
                if let Some(&source) = self.source_issues.get(&i) {
                    if files.contains_key(self.input.sources[source].path.as_str()) {
                        analysis_issues.push(msg);
                    }
                    None
                } else {
                    Some(msg)
                }
            })
            .collect();
        let libraries: BTreeSet<_> = project
            .sources
            .iter()
            .filter(|s| !s.is_header())
            .map(|u| u.library_name())
            .collect();
        let default_lib = if tool == Tool::Slang && libraries.len() > 1 {
            let tops = self
                .hierarchy
                .nodes
                .iter()
                .filter(|n| {
                    n.kind == "module"
                        && project.top.as_ref() == Some(&n.name)
                        && files.contains_key(self.input.sources[n.source].path.as_str())
                })
                .collect::<Vec<_>>();
            let [top] = tops.as_slice() else {
                return Err(invalid("Expected a unique explicit top module"));
            };
            self.input.sources[top.source].library_name()
        } else {
            libraries.first().copied().unwrap_or("work")
        };
        let single_unit = tool == Tool::Slang && self.single_unit;
        let (compiler, capture) =
            evidence::run(tool, &project, sources, default_lib, single_unit).await?;
        Ok(Collection {
            compiler,
            capture,
            positions: Positions(files),
            project,
            single_unit,
            analysis_issues,
        })
    }

    pub async fn compiler_evidence(&self, tool: Tool) -> io::Result<Evidence> {
        let Collection {
            compiler,
            capture,
            positions,
            project,
            single_unit,
            analysis_issues,
        } = self.collect_compiler(tool).await?;
        let mut comparison = Comparison::default();
        let coverage = match tool {
            Tool::Slang => "elaboratedAst",
            Tool::Ghdl => "libraryUnits",
            _ => "compiledPackages",
        };
        let status = if compiler.status != Status::Success || capture.error.is_some() {
            "blocked"
        } else {
            if !analysis_issues.is_empty() {
                comparison
                    .limitations
                    .insert("analysisIssues", analysis_issues.len());
                comparison.skipped += analysis_issues.len();
            }
            if let Some(facts) = &capture.slang {
                comparison.instances(self, facts, &positions);
                comparison.symbols(self, facts, &positions);
            } else {
                comparison.units(self, tool, &capture.units);
            }
            if comparison.mismatched > 0 {
                "mismatch"
            } else if comparison.matched == 0 || comparison.skipped > 0 || capture.version.is_none()
            {
                "partial"
            } else {
                "matched"
            }
        };
        Ok(Evidence {
            schema: 1,
            status,
            coverage,
            root_uri: self.root_uri.clone(),
            input_digest: self.input_digest.clone(),
            snapshot_digest: self.snapshot_digest.clone(),
            open_versions: self.open_versions.clone(),
            project,
            analysis_issues,
            source_uris: self.source_uris.clone(),
            single_unit,
            compiler,
            version: capture.version,
            dependencies: capture.dependencies,
            import_error: capture.error,
            comparison,
        })
    }
}

impl Backend {
    pub(crate) async fn compiler_evidence(&self, q: Request) -> Result<Evidence> {
        if !matches!(q.tool, Tool::Slang | Tool::Ghdl | Tool::Bsc) || !tools::enabled(q.tool) {
            return Err(Error::invalid_params(
                "Compiler evidence disabled for this tool",
            ));
        }
        let query = Query {
            root_uri: q.root_uri,
            xpr: q.xpr,
            target: q.target,
            defines: q.defines,
            single_unit: q.single_unit,
        };
        let before = self.design(query.clone()).await?;
        if before.snapshot_digest != q.snapshot_digest || before.input_digest != q.input_digest {
            return Err(Error::invalid_params("Stale design snapshot"));
        }
        let evidence = {
            let _permit = tools::SLOTS
                .acquire()
                .await
                .map_err(|_| Error::internal_error())?;
            before
                .compiler_evidence(q.tool)
                .await
                .map_err(|e| Error::invalid_params(e.to_string()))?
        };
        before
            .check_snapshot(&self.design(query).await?)
            .map_err(|e| Error::invalid_params(e.to_string()))?;
        Ok(evidence)
    }
}
