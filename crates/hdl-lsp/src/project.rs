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

const MAX_FILE: u64 = hdl_tools::MAX_FILE as u64;
const MAX_TOTAL: u64 = hdl_tools::MAX_TOTAL as u64;
const MAX_FILES: usize = hdl_tools::MAX_FILES;
const MAX_LISTS: usize = 128;

#[derive(Default)]
pub struct Project {
    pub(super) roots: Vec<PathBuf>,
    lists: Option<Vec<PathBuf>>,
    files: BTreeMap<Url, Snapshot<Verilog>>,
    scala_files: BTreeMap<Url, Snapshot<Scala>>,
    pub index_scala: bool,
    scala_without_lists: bool,
    editor_roots: BTreeMap<PathBuf, PathBuf>,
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
        // Keep Scala and Verilog URIs in the editor's spelling (e.g. /var vs /private/var).
        // Scan and read via canonical paths, just like the other disk indexes.
        let mut editor_roots = BTreeMap::new();
        let roots = urls
            .into_iter()
            .filter_map(|url| {
                let editor = url.to_file_path().ok()?;
                let disk = editor.canonicalize().ok()?;
                if disk != editor {
                    editor_roots.insert(disk.clone(), editor);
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
            editor_roots,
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
            editor_roots: self.editor_roots.clone(),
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
            let editor_root = self.editor_root(root);
            let mut discovery = Discovery::default();
            discovery.input.schema = 1;
            discovery.input.target = "design".into();
            discovery.input.revision = 1;
            let scan_disk = self.lists.as_ref().is_none_or(|lists| !lists.is_empty());
            let discover_scala = self.index_scala && (scan_disk || self.scala_without_lists);
            let mut discover_vhdl = self.index_vhdl && scan_disk;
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
            } else {
                match hdl_project::vivado::discover(root).and_then(|file| {
                    file.map(|p| hdl_project::vivado::read(root, &self.roots, &p, "design"))
                        .transpose()
                }) {
                    Ok(Some(input)) => {
                        discover_vhdl = false;
                        if self.index_vhdl {
                            for unit in input.for_family(hdl_project::Family::Vhdl).sources {
                                discovery.vhdl.insert(root.join(unit.path));
                            }
                        }
                        discovery.input = input.for_family(hdl_project::Family::Verilog);
                        discovery
                            .paths
                            .extend(discovery.input.sources.iter().map(|u| root.join(&u.path)));
                    }
                    Err(e) => {
                        discover_vhdl = false;
                        discovery.warnings.push(e.to_string());
                    }
                    Ok(None) if root.join("files.f").is_file() => {
                        discovery.list(root, &root.join("files.f"))
                    }
                    Ok(None) => discover_sv = true,
                }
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
            let before = discovery.input.sources.len();
            discovery
                .input
                .sources
                .retain(|s| belongs_here(&root.join(&s.path)));
            if !discover_sv && before != discovery.input.sources.len() {
                discovery
                    .warnings
                    .push("Source belongs to a nested workspace".into());
            }
            // Append only referenced headers, keeping explicit compilation order.
            // The same membership feeds the index, graph and tool snapshots.
            let mut pending = 0;
            let mut probes = 65536usize;
            while pending < discovery.input.sources.len() {
                let unit = &discovery.input.sources[pending];
                pending += 1;
                let path = root.join(&unit.path);
                let editor_path = editor_root.join(&unit.path);
                if let Err(message) = load_snapshot(
                    &path,
                    Some(&editor_path),
                    &self.files,
                    &mut next.files,
                    changed,
                    &mut remaining,
                ) {
                    discovery.warnings.push(format!("{message} {}", unit.path));
                    continue;
                }
                let Ok(uri) = Url::from_file_path(&editor_path) else {
                    continue;
                };
                let doc = &next.files[&uri].doc;
                let mut headers = vec![];
                for (_, name, _) in doc
                    .analysis
                    .dependencies
                    .iter()
                    .filter(|(kind, _, _)| *kind == "include")
                {
                    for header in crate::graph::include_paths(
                        root,
                        &discovery.input.include_dirs,
                        &path,
                        name,
                    ) {
                        if probes == 0 {
                            break;
                        }
                        probes -= 1;
                        if !matches!(
                            header.extension().and_then(|s| s.to_str()),
                            Some("svh" | "vh")
                        ) || !belongs_here(&header)
                            || discovery.paths.contains(&header)
                            || !header.is_file()
                            || header.is_symlink()
                            || header.canonicalize().ok().as_ref() != Some(&header)
                        {
                            continue;
                        }
                        headers.push(header);
                    }
                }
                for header in headers {
                    if discovery.paths.contains(&header) {
                        continue;
                    }
                    if discovery.input.sources.len() >= MAX_FILES {
                        probes = 0;
                        break;
                    }
                    discovery.add(root, header, None);
                    discovery.input.sources.last_mut().unwrap().origin = "include".into();
                }
            }
            if probes == 0 {
                discovery
                    .warnings
                    .push("Header discovery limit reached".into());
            }
            // Each additional language has its own budget and never enters SV input or digests.
            for path in discovery.scala.into_iter().filter(|p| belongs_here(p)) {
                let alias = self
                    .editor_roots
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
            warnings.extend(discovery.warnings.clone());
            discovery.input.issues.extend(discovery.warnings);
            if let Some(old) = self
                .inputs
                .get(root)
                .filter(|_| !self.overrides.contains_key(root))
            {
                discovery.input.revision = old.revision;
                if &discovery.input != old
                    || discovery.input.sources.iter().any(|unit| {
                        let Ok(uri) = Url::from_file_path(editor_root.join(&unit.path)) else {
                            return true;
                        };
                        self.files.get(&uri).map(|s| &s.hash)
                            != next.files.get(&uri).map(|s| &s.hash)
                    })
                {
                    discovery.input.revision = old.revision.saturating_add(1);
                }
            }
            next.inputs.insert(root.clone(), discovery.input);
        }
        (next, warnings)
    }

    pub fn editor_root<'a>(&'a self, root: &'a Path) -> &'a Path {
        self.editor_roots.get(root).map_or(root, PathBuf::as_path)
    }

    pub fn root(&self, uri: &Url) -> Option<PathBuf> {
        let path = uri.to_file_path().ok()?.canonicalize().ok()?;
        self.roots.contains(&path).then_some(path)
    }

    pub(super) fn saved_sv(&self, uri: &Url, doc: &Arc<Document<Verilog>>) -> bool {
        self.files
            .get(uri)
            .is_some_and(|s| Arc::ptr_eq(doc, &s.doc))
    }

    pub(super) fn saved_vhdl(&self, uri: &Url, doc: &Arc<Document<Vhdl>>) -> bool {
        self.vhdl_files
            .get(uri)
            .is_some_and(|s| Arc::ptr_eq(doc, &s.doc))
    }

    pub fn digests(&self) -> crate::graph::Disk {
        self.files
            .iter()
            .map(|(uri, s)| (uri.clone(), (s.hash.clone(), s.doc.clone())))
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
            let root = next.editor_root(root);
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
                    if let Ok(uri) = Url::from_file_path(next.editor_root(root).join(&unit.path)) {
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
    library: String,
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
            library: self.library.clone(),
            library_file: false,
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
                        } else {
                            self.warnings.push(format!("Missing option value: {token}"));
                        }
                    }
                    "-v" | "-work" | "-top" | "--top" => {
                        let Some(arg) = tokens.next() else {
                            self.warnings.push(format!("Missing option value: {token}"));
                            continue;
                        };
                        match token.as_str() {
                            "-work" => self.library = arg,
                            "-v" => {
                                if let Some(file) = self.inside(root, &base.join(arg)) {
                                    let count = self.input.sources.len();
                                    self.add(root, file, None);
                                    if let Some(unit) = self.input.sources.get_mut(count) {
                                        unit.library_file = true;
                                    }
                                }
                            }
                            _ => self.input.top = Some(arg),
                        }
                    }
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
        } else if c == '"' || (c == '\'' && current.is_empty()) {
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
