//! Disk snapshots for Verilog/SV. Open buffers always take precedence.
use crate::graph::{relative, Input, Unit};
use hdl_core::{Document, Workspace};
use hdl_verilog::Verilog;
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
    files: BTreeMap<Url, Snapshot>,
    pub watch: bool,
    pub caches: BTreeMap<PathBuf, crate::graph::Cache>,
    pub overrides: BTreeMap<PathBuf, Input>,
    pub inputs: BTreeMap<PathBuf, Input>,
}

#[derive(Clone)]
struct Snapshot {
    modified: Option<SystemTime>,
    len: u64,
    hash: String,
    doc: Arc<Document<Verilog>>,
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
        let roots = urls
            .into_iter()
            .filter_map(|url| url.to_file_path().ok()?.canonicalize().ok())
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
            overrides: self.overrides.clone(),
            ..Default::default()
        };
        let mut warnings = vec![];
        let mut remaining = MAX_TOTAL;
        for root in &self.roots {
            let mut discovery = Discovery::default();
            discovery.input.schema = 1;
            discovery.input.target = "design".into();
            discovery.input.revision = self.inputs.get(root).map_or(1, |i| i.revision + 1);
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
                discovery.walk(root);
                discovery.input.sources.sort_by(|a, b| a.path.cmp(&b.path));
            }
            discovery.input.sources.retain(|s| {
                let path = root.join(&s.path);
                !self.roots.iter().any(|other| {
                    other != root && other.starts_with(root) && path.starts_with(other)
                })
            });
            for unit in &discovery.input.sources {
                let path = root.join(&unit.path);
                let Ok(uri) = Url::from_file_path(&path) else {
                    continue;
                };
                let Ok(meta) = path.metadata() else {
                    discovery.warnings.push(format!("Missing {}", unit.path));
                    continue;
                };
                if meta.len() > MAX_FILE || meta.len() > remaining || next.files.len() >= MAX_FILES
                {
                    discovery.warnings.push(format!(
                        "Index size limit reached, skipped {}",
                        path.display()
                    ));
                    continue;
                }
                remaining -= meta.len();
                let modified = meta.modified().ok();
                if let Some(old) = self.files.get(&uri).filter(|old| {
                    !changed.contains(&uri)
                        && modified.is_some()
                        && old.modified == modified
                        && old.len == meta.len()
                }) {
                    next.files.insert(uri, old.clone());
                    continue;
                }
                let Some((doc, _)) =
                    read(&path, MAX_FILE).and_then(|text| Document::parse(text, 0))
                else {
                    discovery
                        .warnings
                        .push(format!("Could not read {}", path.display()));
                    continue;
                };
                next.files.insert(
                    uri,
                    Snapshot {
                        modified,
                        len: meta.len(),
                        hash: format!("{:x}", Sha256::digest(doc.source().text())),
                        doc: Arc::new(doc),
                    },
                );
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

    pub fn apply(&mut self, next: Self, index: &mut Workspace<Verilog>) {
        for (uri, old) in &self.files {
            if index
                .docs
                .get(uri)
                .is_some_and(|doc| Arc::ptr_eq(doc, &old.doc))
                && next
                    .files
                    .get(uri)
                    .is_none_or(|new| !Arc::ptr_eq(&old.doc, &new.doc))
            {
                index.remove(uri);
            }
        }
        for (uri, new) in &next.files {
            if !index.docs.contains_key(uri) {
                index.insert_shared(uri.clone(), new.doc.clone());
            }
        }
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

    /// Return whether the disk snapshot needs a refresh. A client may save
    /// and close a file before its watched-file notification arrives.
    pub fn restore(&self, uri: &Url, index: &mut Workspace<Verilog>) -> bool {
        index.remove(uri);
        if let Some(file) = self.files.get(uri) {
            index.insert_shared(uri.clone(), file.doc.clone());
            let meta = uri.to_file_path().ok().and_then(|p| p.metadata().ok());
            return meta.is_none_or(|m| {
                file.modified.is_none() || file.modified != m.modified().ok() || file.len != m.len()
            });
        }
        false
    }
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
    fn walk(&mut self, root: &Path) {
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
                } else if kind.is_file() && source(&entry.path()) {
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
