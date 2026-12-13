//! Independent disk snapshots for SV, Scala, VHDL and Tcl/XDC. Open buffers always take precedence.
use crate::graph::{relative, Input, Unit};
use hdl_core::{Analysis, Document, Workspace};
use hdl_scala::Scala;
use hdl_tcl::Tcl;
use hdl_verilog::Verilog;
use hdl_vhdl::Vhdl;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::Arc,
    time::SystemTime,
};
use tower_lsp::lsp_types::{InitializeParams, Url};

const MAX_FILE: u64 = 2 << 20;
const MAX_TOTAL: u64 = 16 << 20;
const MAX_FILES: usize = 4096;
const MAX_LISTS: usize = 128;

#[derive(Default)]
pub struct Project {
    roots: Vec<PathBuf>,
    lists: Option<Vec<PathBuf>>,
    files: BTreeMap<Url, Snapshot<Verilog>>,
    scala_files: BTreeMap<Url, Snapshot<Scala>>,
    pub index_scala: bool,
    scala_without_lists: bool,
    scala_roots: BTreeMap<PathBuf, PathBuf>,
    vhdl_files: Files<Vhdl>,
    pub index_vhdl: bool,
    tcl_files: Files<Tcl>,
    pub index_tcl: bool,
    pub watch: bool,
    pub caches: BTreeMap<PathBuf, crate::graph::Cache>,
    pub overrides: BTreeMap<PathBuf, Input>,
    pub inputs: BTreeMap<PathBuf, Input>,
}

struct Snapshot<A> {
    modified: Option<SystemTime>,
    len: u64,
    hash: String,
    doc: Arc<Document<A>>,
}

impl Project {
    pub fn new(params: &InitializeParams) -> Self {
        let mut urls: Vec<_> = params
            .workspace_folders
            .iter()
            .flatten()
            .map(|f| &f.uri)
            .collect();
        if urls.is_empty() {
            urls.extend(params.root_uri.iter());
        }
        // Keep Scala URIs in the editor's spelling (e.g. /var vs /private/var).
        // Scan and read via canonical paths, just like the other disk indexes.
        let mut scala_roots = BTreeMap::new();
        let roots = urls
            .into_iter()
            .filter_map(|url| {
                let editor = url.to_file_path().ok()?;
                let disk = editor.canonicalize().ok()?;
                if disk != editor {
                    scala_roots.insert(disk.clone(), editor);
                }
                Some(disk)
            })
            .filter(|p| p.is_dir() && p.parent().is_some())
            .collect();
        let lists = params
            .initialization_options
            .as_ref()
            .and_then(|v| v.get("fileLists"))
            .and_then(|v| v.as_array())
            .map(|items| {
                items
                    .iter()
                    .filter_map(|v| v.as_str().map(PathBuf::from))
                    .collect()
            });
        let watch = params
            .capabilities
            .workspace
            .as_ref()
            .and_then(|w| w.did_change_watched_files.as_ref())
            .and_then(|w| w.dynamic_registration)
            .unwrap_or(false);
        Self {
            roots,
            lists,
            scala_roots,
            scala_without_lists: params
                .initialization_options
                .as_ref()
                .and_then(|o| o.get("scalaWithoutFileLists"))
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            index_scala: params
                .initialization_options
                .as_ref()
                .and_then(|o| o.get("indexScala"))
                .and_then(|v| v.as_bool())
                .unwrap_or(true),
            index_vhdl: params
                .initialization_options
                .as_ref()
                .and_then(|o| o.get("indexVhdl"))
                .and_then(|v| v.as_bool())
                .unwrap_or(true),
            index_tcl: params
                .initialization_options
                .as_ref()
                .and_then(|o| o.get("indexTcl"))
                .and_then(|v| v.as_bool())
                .unwrap_or(true),
            watch,
            ..Default::default()
        }
    }

    // Called on a blocking worker, without holding the live workspace lock.
    pub fn scan(&self, changed: &HashSet<Url>) -> (Self, Vec<String>) {
        let mut next = Self {
            roots: self.roots.clone(),
            lists: self.lists.clone(),
            watch: self.watch,
            index_scala: self.index_scala,
            scala_without_lists: self.scala_without_lists,
            scala_roots: self.scala_roots.clone(),
            index_vhdl: self.index_vhdl,
            index_tcl: self.index_tcl,
            overrides: self.overrides.clone(),
            ..Default::default()
        };
        let mut warnings = vec![];
        let mut remaining = MAX_TOTAL;
        let mut scala_remaining = MAX_TOTAL;
        let mut vhdl_remaining = MAX_TOTAL;
        let mut tcl_remaining = MAX_TOTAL;
        for root in &self.roots {
            let mut discovery = Discovery::default();
            discovery.input.schema = 1;
            discovery.input.target = "design".into();
            discovery.input.revision = self.inputs.get(root).map_or(1, |i| i.revision + 1);
            let scan_disk = self.lists.as_ref().is_none_or(|lists| !lists.is_empty());
            let discover_scala = self.index_scala && (scan_disk || self.scala_without_lists);
            let discover_vhdl = self.index_vhdl && scan_disk;
            let discover_tcl = self.index_tcl && scan_disk;
            let mut discover_sv = false;
            if let Some(input) = self.overrides.get(root) {
                discovery.input = input.clone();
                discovery.input.sources.clear();
                discovery.input.include_dirs.clear();
                for dir in &input.include_dirs {
                    discovery.include(root, &root.join(dir));
                }
                for unit in &input.sources {
                    let path = root.join(&unit.path);
                    if let Some(file) = discovery.inside(root, &path) {
                        discovery.add(root, file, Some(unit.clone()));
                    }
                }
            } else if let Some(lists) = &self.lists {
                for list in lists {
                    discovery.list(root, &root.join(list));
                }
            } else if root.join("files.f").is_file() {
                discovery.list(root, &root.join("files.f"));
            } else {
                discover_sv = true;
            }
            if discover_sv || discover_scala || discover_vhdl || discover_tcl {
                discovery.walk(
                    root,
                    discover_sv,
                    discover_scala,
                    discover_vhdl,
                    discover_tcl,
                );
            }
            if discover_sv {
                discovery.input.sources.sort_by(|a, b| a.path.cmp(&b.path));
            }
            let belongs_here = |path: &Path| {
                !self.roots.iter().any(|other| {
                    other != root && other.starts_with(root) && path.starts_with(other)
                })
            };
            discovery
                .input
                .sources
                .retain(|s| belongs_here(&root.join(&s.path)));
            // Each additional language has its own budget and never enters SV input or digests.
            for path in discovery.scala.into_iter().filter(|p| belongs_here(p)) {
                let alias = self
                    .scala_roots
                    .get(root)
                    .and_then(|dir| Some(dir.join(path.strip_prefix(root).ok()?)));
                if let Err(msg) = load_snapshot(
                    &path,
                    alias.as_deref(),
                    &self.scala_files,
                    &mut next.scala_files,
                    changed,
                    &mut scala_remaining,
                ) {
                    warnings.push(format!("{msg} {}", path.display()));
                }
            }
            load_additional(
                discovery.vhdl.into_iter().filter(|p| belongs_here(p)),
                &self.vhdl_files,
                &mut next.vhdl_files,
                changed,
                &mut vhdl_remaining,
                &mut warnings,
            );
            load_additional(
                discovery.tcl.into_iter().filter(|p| belongs_here(p)),
                &self.tcl_files,
                &mut next.tcl_files,
                changed,
                &mut tcl_remaining,
                &mut warnings,
            );
            for unit in &discovery.input.sources {
                let path = root.join(&unit.path);
                if let Err(message) = load_snapshot(
                    &path,
                    None,
                    &self.files,
                    &mut next.files,
                    changed,
                    &mut remaining,
                ) {
                    discovery.warnings.push(format!("{message} {}", unit.path));
                }
            }
            warnings.extend(discovery.warnings.clone());
            discovery.input.issues.extend(discovery.warnings);
            next.inputs.insert(root.clone(), discovery.input);
        }
        (next, warnings)
    }

    pub fn root(&self, uri: &Url) -> Option<PathBuf> {
        let path = uri.to_file_path().ok()?.canonicalize().ok()?;
        self.roots.contains(&path).then_some(path)
    }

    pub fn digests(&self) -> BTreeMap<Url, String> {
        self.files
            .iter()
            .map(|(uri, s)| (uri.clone(), s.hash.clone()))
            .collect()
    }

    pub fn apply(
        &mut self,
        next: Self,
        index: &mut Workspace<Verilog>,
        scala: &mut Workspace<Scala>,
        vhdl: &mut Workspace<Vhdl>,
        tcl: &mut Workspace<Tcl>,
    ) {
        overlay(&self.files, &next.files, index);
        overlay(&self.scala_files, &next.scala_files, scala);
        overlay(&self.vhdl_files, &next.vhdl_files, vhdl);
        overlay(&self.tcl_files, &next.tcl_files, tcl);
        index.membership.clear();
        for (root, input) in &next.inputs {
            if !next.overrides.contains_key(root)
                && next.lists.as_ref().is_none_or(Vec::is_empty)
                && !root.join("files.f").is_file()
            {
                continue;
            }
            if let Ok(uri) = Url::from_file_path(root) {
                if let Some(owner) = index.owner(&uri).cloned() {
                    index.membership.insert(
                        owner,
                        input
                            .sources
                            .iter()
                            .filter_map(|s| Url::from_file_path(root.join(&s.path)).ok())
                            .collect(),
                    );
                }
            }
        }
        index.libraries.clear();
        for (root, input) in &next.inputs {
            for unit in &input.sources {
                if !unit.library.is_empty() {
                    if let Ok(uri) = Url::from_file_path(root.join(&unit.path)) {
                        index.libraries.insert(uri, unit.library.clone());
                    }
                }
            }
        }
        let mut next = next;
        next.caches = std::mem::take(&mut self.caches);
        *self = next;
    }

    pub fn restore(
        &self,
        uri: &Url,
        index: &mut Workspace<Verilog>,
        scala: &mut Workspace<Scala>,
        vhdl: &mut Workspace<Vhdl>,
        tcl: &mut Workspace<Tcl>,
    ) -> bool {
        if tcl.docs.contains_key(uri) {
            restore(uri, &self.tcl_files, tcl)
        } else if vhdl.docs.contains_key(uri) {
            restore(uri, &self.vhdl_files, vhdl)
        } else if scala.docs.contains_key(uri) {
            restore(uri, &self.scala_files, scala)
        } else {
            restore(uri, &self.files, index)
        }
    }
}

type Files<A> = BTreeMap<Url, Snapshot<A>>;

fn load_additional<A: Analysis>(
    paths: impl Iterator<Item = PathBuf>,
    previous: &Files<A>,
    incoming: &mut Files<A>,
    changed: &HashSet<Url>,
    remaining: &mut u64,
    warnings: &mut Vec<String>,
) {
    for path in paths {
        if let Err(msg) = load_snapshot(&path, None, previous, incoming, changed, remaining) {
            warnings.push(format!("{msg} {}", path.display()));
        }
    }
}

fn load_snapshot<A: Analysis>(
    path: &Path,
    editor_path: Option<&Path>,
    previous: &Files<A>,
    incoming: &mut Files<A>,
    changed: &HashSet<Url>,
    remaining: &mut u64,
) -> Result<(), &'static str> {
    let uri = Url::from_file_path(editor_path.unwrap_or(path)).map_err(|_| "Invalid file path")?;
    let meta = path.metadata().map_err(|_| "Missing")?;
    if meta.len() > MAX_FILE || meta.len() > *remaining || incoming.len() >= MAX_FILES {
        return Err("Index size limit reached, skipped");
    }
    *remaining -= meta.len();
    let modified = meta.modified().ok();
    let (doc, hash) = if let Some(old) = previous.get(&uri).filter(|old| {
        !changed.contains(&uri)
            && modified.is_some()
            && old.modified == modified
            && old.len == meta.len()
    }) {
        (old.doc.clone(), old.hash.clone())
    } else {
        let (doc, _) = read(path, MAX_FILE)
            .and_then(|text| Document::parse(text, 0))
            .ok_or("Could not read")?;
        let hash = format!("{:x}", Sha256::digest(doc.source().text()));
        (Arc::new(doc), hash)
    };
    incoming.insert(
        uri,
        Snapshot {
            modified,
            len: meta.len(),
            hash,
            doc,
        },
    );
    Ok(())
}

fn overlay<A: Analysis>(previous: &Files<A>, incoming: &Files<A>, index: &mut Workspace<A>) {
    for (uri, old) in previous {
        if index
            .docs
            .get(uri)
            .is_some_and(|doc| Arc::ptr_eq(doc, &old.doc))
            && incoming
                .get(uri)
                .is_none_or(|new| !Arc::ptr_eq(&old.doc, &new.doc))
        {
            index.remove(uri);
        }
    }
    for (uri, new) in incoming {
        if !index.docs.contains_key(uri) {
            index.insert_shared(uri.clone(), new.doc.clone());
        }
    }
}

// A save can race the watched-file notification when the client closes a buffer.
fn restore<A: Analysis>(uri: &Url, files: &Files<A>, index: &mut Workspace<A>) -> bool {
    index.remove(uri);
    if let Some(file) = files.get(uri) {
        index.insert_shared(uri.clone(), file.doc.clone());
        let meta = uri.to_file_path().ok().and_then(|p| p.metadata().ok());
        return meta.is_none_or(|m| {
            file.modified.is_none() || file.modified != m.modified().ok() || file.len != m.len()
        });
    }
    false
}

fn read(path: &Path, max: u64) -> Option<String> {
    let mut text = String::new();
    fs::File::open(path)
        .ok()?
        .take(max + 1)
        .read_to_string(&mut text)
        .ok()?;
    (text.len() as u64 <= max).then_some(text)
}

fn source(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|s| s.to_str()),
        Some("v" | "vh" | "vl" | "sv" | "svh")
    )
}

#[derive(Default)]
struct Discovery {
    scala: BTreeSet<PathBuf>,
    vhdl: BTreeSet<PathBuf>,
    tcl: BTreeSet<PathBuf>,
    paths: BTreeSet<PathBuf>,
    input: Input,
    active: HashSet<PathBuf>,
    visited: HashSet<PathBuf>,
    warnings: Vec<String>,
}

impl Discovery {
    fn add(&mut self, root: &Path, path: PathBuf, unit: Option<Unit>) {
        let rel = relative(root, &path);
        if !source(&path) {
            self.warnings.push(format!("Unsupported source: {rel}"));
            return;
        }
        if !self.paths.insert(path.clone()) {
            self.warnings.push(format!("Duplicate source: {rel}"));
            return;
        }
        let mut unit = unit.unwrap_or_else(|| Unit {
            path: String::new(),
            language: if matches!(
                path.extension().and_then(|e| e.to_str()),
                Some("sv" | "svh")
            ) {
                "systemverilog"
            } else {
                "verilog"
            }
            .into(),
            origin: if self.visited.is_empty() {
                "scan"
            } else {
                "filelist"
            }
            .into(),
            library: String::new(),
        });
        unit.path = rel;
        self.input.sources.push(unit);
    }

    fn include(&mut self, root: &Path, path: &Path) {
        if let Ok(dir) = path.canonicalize() {
            if dir.starts_with(root) && dir.is_dir() {
                self.input.include_dirs.push(relative(root, &dir));
                return;
            }
        }
        self.warnings.push(format!(
            "Missing or outside include directory: {}",
            path.display()
        ));
    }
    fn walk(
        &mut self,
        root: &Path,
        discover_sv: bool,
        discover_scala: bool,
        discover_vhdl: bool,
        discover_tcl: bool,
    ) {
        let mut pending = vec![root.to_path_buf()];
        while let Some(dir) = pending.pop() {
            let Ok(entries) = fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                if name.starts_with('.') {
                    continue;
                }
                let Ok(kind) = entry.file_type() else {
                    continue;
                };
                if kind.is_dir()
                    && !matches!(
                        name.as_ref(),
                        "target" | "build" | "out" | "obj_dir" | "node_modules" | "grammars"
                    )
                {
                    pending.push(entry.path());
                } else if discover_vhdl
                    && kind.is_file()
                    && entry
                        .path()
                        .extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(hdl_vhdl::extension)
                {
                    self.vhdl.insert(entry.path());
                } else if discover_tcl
                    && kind.is_file()
                    && entry
                        .path()
                        .extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(hdl_tcl::extension)
                {
                    self.tcl.insert(entry.path());
                } else if discover_scala
                    && kind.is_file()
                    && entry.path().extension().is_some_and(|e| e == "scala")
                {
                    self.scala.insert(entry.path());
                } else if discover_sv && kind.is_file() && source(&entry.path()) {
                    self.add(root, entry.path(), None);
                }
            }
        }
    }

    // File lists are data only. Never invoke a shell or expand environment variables.
    fn list(&mut self, root: &Path, path: &Path) {
        let Some(path) = self.inside(root, path) else {
            return;
        };
        if self.active.contains(&path) {
            self.warnings
                .push(format!("File list cycle: {}", relative(root, &path)));
            return;
        }
        if self.visited.contains(&path) {
            return;
        }
        if self.visited.len() >= MAX_LISTS {
            self.warnings.push("Too many nested file lists".into());
            return;
        }
        self.visited.insert(path.clone());
        let Some(text) = read(&path, 256 * 1024) else {
            self.warnings
                .push(format!("Cannot read file list {}", path.display()));
            return;
        };
        self.active.insert(path.clone());
        let base = path.parent().unwrap();
        for line in text.lines() {
            let mut tokens = tokens(line).into_iter();
            while let Some(token) = tokens.next() {
                match token.as_str() {
                    "-f" | "-F" => {
                        if let Some(name) = tokens.next() {
                            self.list(root, &base.join(name));
                        }
                    }
                    "-v" => continue,
                    "-I" | "-D" => {
                        if let Some(arg) = tokens.next() {
                            if token == "-I" {
                                self.include(root, &base.join(arg));
                            } else {
                                self.input.defines.push(arg)
                            }
                        } else {
                            self.warnings.push(format!("Missing option value: {token}"))
                        }
                    }
                    _ if token.starts_with("+define+") => self
                        .input
                        .defines
                        .extend(token[8..].split('+').map(str::to_owned)),
                    _ if token.starts_with("+incdir+") => {
                        for arg in token[8..].split('+') {
                            self.include(root, &base.join(arg));
                        }
                    }
                    _ if token.starts_with("-I") => self.include(root, &base.join(&token[2..])),
                    _ if token.starts_with("-D") => self.input.defines.push(token[2..].into()),
                    _ if source(Path::new(&token)) => {
                        if let Some(file) = self.inside(root, &base.join(token)) {
                            self.add(root, file, None);
                        }
                    }
                    _ => self
                        .warnings
                        .push(format!("Unsupported file list entry: {token}")),
                }
            }
        }
        self.active.remove(&path);
    }

    fn inside(&mut self, root: &Path, path: &Path) -> Option<PathBuf> {
        if let Ok(real) = path.canonicalize() {
            if real.starts_with(root) && real.is_file() && !path.is_symlink() {
                return Some(real);
            }
        }
        self.warnings
            .push(format!("Missing or outside workspace: {}", path.display()));
        None
    }
}

fn tokens(line: &str) -> Vec<String> {
    let mut words = vec![];
    let mut current = String::new();
    let mut quote = None;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if let Some(end) = quote {
            if c == end {
                quote = None
            } else {
                current.push(c)
            }
        } else if matches!(c, '"' | '\'') {
            quote = Some(c)
        } else if c == '#' || (c == '/' && chars.peek() == Some(&'/')) {
            break;
        } else if c.is_whitespace() {
            if !current.is_empty() {
                words.push(std::mem::take(&mut current))
            }
        } else {
            current.push(c)
        }
    }
    if !current.is_empty() {
        words.push(current)
    }
    words
}
