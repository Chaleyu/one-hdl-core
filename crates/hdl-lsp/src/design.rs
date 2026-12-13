//! Read-only mixed-language design queries over immutable editor and disk snapshots.
mod cache;
pub(crate) mod evidence;
mod interfaces;
pub(super) use cache::Cache;
pub(crate) mod semantic;
pub(crate) mod trace;
use super::{compile::packages, disk_project, graph, Backend, Bsv, Mode, Verilog, Vhdl};
use hdl_core::Document;
use hdl_project::{
    hierarchy::{Edge, Hierarchy, Node},
    vivado, Family, ProjectInput,
};
use hdl_tools::{Tool, MAX_FILE, MAX_TOTAL};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    io,
    path::{Path, PathBuf},
    sync::Arc,
};
use tower_lsp::{
    jsonrpc::{Error, Result},
    lsp_types::*,
};

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Query {
    root_uri: Url,
    xpr: Option<PathBuf>,
    target: Option<String>,
    #[serde(default)]
    defines: Vec<String>,
    #[serde(default)]
    single_unit: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    #[serde(skip)]
    files: Vec<String>,
    #[serde(skip)]
    source_issues: BTreeMap<usize, usize>,
    root_uri: Url,
    xpr: Option<String>,
    #[serde(flatten)]
    input: ProjectInput,
    bsv_defines: Vec<String>,
    preprocessing: Vec<hdl_preprocessor::Unit>,
    single_unit: bool,
    semantics: hdl_semantic::Model,
    source_uris: Vec<Url>,
    input_digest: String,
    snapshot_digest: String,
    open_versions: BTreeMap<Url, i32>,
    completeness: &'static str,
    #[serde(flatten)]
    hierarchy: Hierarchy,
    #[serde(flatten)]
    pub interfaces: interfaces::Summary,
}

fn invalid(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, msg)
}
fn uri(path: &Path) -> io::Result<Url> {
    Url::from_file_path(path).map_err(|_| invalid("Bad project URI"))
}

#[derive(Default)]
struct Context {
    cache: Option<Arc<Cache>>,
    defines: Vec<String>,
    single_unit: bool,
    roots: Vec<PathBuf>,
    sv: Option<ProjectInput>,
    buffers: BTreeMap<Url, Buffer>,
}

enum Buffer {
    Sv(Arc<Document<Verilog>>),
    Vhdl(Arc<Document<Vhdl>>),
    Bsv(Arc<Document<Bsv>>),
}

impl Buffer {
    fn content(&self) -> (&str, i32) {
        match self {
            Self::Sv(d) => (d.source().text(), d.version()),
            Self::Vhdl(d) => (d.source().text(), d.version()),
            Self::Bsv(d) => (d.source().text(), d.version()),
        }
    }
}

pub fn inspect_design(root: &Path, xpr: Option<PathBuf>, target: &str) -> io::Result<Report> {
    inspect_configured_design(root, xpr, target, vec![], false)
}
pub fn inspect_configured_design(
    root: &Path,
    xpr: Option<PathBuf>,
    target: &str,
    defines: Vec<String>,
    single_unit: bool,
) -> io::Result<Report> {
    let root = root.canonicalize()?;
    build(
        &root,
        &root,
        xpr,
        target,
        Context {
            defines,
            single_unit,
            ..Context::default()
        },
    )
    .map(|r| Arc::into_inner(r).expect("Uncached CLI report"))
}

fn build(
    root: &Path,
    editor: &Path,
    xpr: Option<PathBuf>,
    target: &str,
    ctx: Context,
) -> io::Result<Arc<Report>> {
    let xpr = match xpr {
        Some(p) => Some(root.join(p)),
        None => vivado::discover(root)?,
    };
    let mut bsv_defines = vec![];
    let mut input = if let Some(path) = &xpr {
        let mut model = vivado::read(root, &ctx.roots, path, target)?;
        if let Some(sidecar) = packages::bsv_sidecar(root, &ctx.roots, &model)? {
            bsv_defines = sidecar.defines;
            model.sources.extend(sidecar.sources);
        }
        model
    } else {
        if target != "design" {
            return Err(invalid("Simulation selection requires XPR"));
        }
        let mut merged = match ctx.sv {
            Some(s) => s,
            None => disk_project(root)?
                .0
                .inputs
                .remove(root)
                .ok_or_else(|| invalid("Missing design input"))?,
        };
        for tool in [Tool::Ghdl, Tool::Bsc] {
            let part = packages::select(root, &ctx.roots, tool)?;
            if tool == Tool::Bsc {
                bsv_defines = part.defines;
            }
            merged.sources.extend(part.sources);
        }
        merged
    };
    input.sources.retain(|s| {
        !ctx.roots
            .iter()
            .any(|r| r != root && r.starts_with(root) && root.join(&s.path).starts_with(r))
    });
    if ctx
        .defines
        .iter()
        .any(|v| v.contains(['\n', '\r', '\0']) || v.starts_with('=') || v.is_empty())
    {
        return Err(invalid("Invalid macro definition"));
    }
    input.defines.extend(ctx.defines);
    if input.defines.iter().map(String::len).sum::<usize>() > 65536 || input.defines.len() > 4096 {
        return Err(invalid("Too many project macros"));
    }
    let paths: Vec<_> = input
        .sources
        .iter()
        .map(|u| PathBuf::from(&u.path))
        .collect();
    let sources = hdl_tools::read_files(root, &paths)?;
    let mut graph = Hierarchy::default();
    let mut semantics = hdl_semantic::Model::default();
    let mut files = Vec::new();
    let mut preprocessing = vec![];
    let mut index = interfaces::Index::default();
    let mut source_uris = vec![];
    let mut open_versions = BTreeMap::new();
    let mut disk = Sha256::new();
    disk.update(graph::configuration(&input));
    disk.update(serde_json::to_vec(&bsv_defines)?);
    disk.update([u8::from(ctx.single_unit)]);
    index.load_baseline(root, &mut disk)?;
    let mut live = disk.clone();
    let mut remaining = MAX_TOTAL;
    for (id, source) in sources.into_iter().enumerate() {
        if source.path != paths[id]
            || ctx
                .roots
                .iter()
                .any(|p| p != root && p.starts_with(root) && root.join(&source.path).starts_with(p))
        {
            return Err(invalid("Source outside active project"));
        }
        let file = uri(&editor.join(&source.path))?;
        disk.update(Sha256::digest(&source.text));
        let text = if let Some(doc) = ctx.buffers.get(&file) {
            let (text, version) = doc.content();
            open_versions.insert(file.clone(), version);
            text
        } else {
            &source.text
        };
        if text.len() > remaining.min(MAX_FILE) {
            return Err(invalid("Design snapshot too large"));
        }
        remaining -= text.len();
        live.update(Sha256::digest(text));
        source_uris.push(file);
        if text != source.text {
            index.dirty.insert(id);
        }
        index.hashes.push(format!("{:x}", Sha256::digest(text)));
        files.push(text.to_owned());
    }
    let input_digest = format!("{:x}", disk.finalize());
    let snapshot_digest = format!("{:x}", live.finalize());
    // Always resolve project inputs and hash disk and overlays before a hit.
    // Project revision, origins and issues are visible even if the text is unchanged.
    let key = if let Some(cache) = &ctx.cache {
        let bytes = serde_json::to_vec(&(
            root,
            editor,
            &xpr,
            &input,
            &input_digest,
            &snapshot_digest,
            &open_versions,
        ))?;
        let key = Sha256::digest(bytes).into();
        if let Some(report) = cache.get(key) {
            return Ok(report);
        }
        Some((cache, key))
    } else {
        None
    };
    let members: BTreeMap<_, _> = paths
        .iter()
        .enumerate()
        .filter(|(_, p)| Family::source(p) == Some(Family::Verilog))
        .map(|(i, p)| (root.join(p), i))
        .collect();
    let resolve = |id: usize, name: &str| {
        graph::include_paths(root, &input.include_dirs, &root.join(&paths[id]), name)
            .find_map(|p| members.get(&p).copied())
    };
    let mut shared = hdl_preprocessor::Context::new(&input.defines);
    let mut expanded = 0usize;
    let mut source_issues = BTreeMap::new();
    for (id, text) in files.iter().enumerate() {
        let path = &paths[id];
        let library = input.sources[id].library_name();
        let first_issue = input.issues.len();
        match Family::source(path) {
            Some(Family::Verilog) => {
                let mut local;
                let pp = if ctx.single_unit && !input.sources[id].is_header() {
                    &mut shared
                } else {
                    local = hdl_preprocessor::Context::new(&input.defines);
                    &mut local
                };
                let mut unit = pp.process(id, &files, &resolve);
                let mut columns = hdl_core::ColumnMap::default();
                let active = if unit.issues.is_empty() {
                    for e in &unit.expansions {
                        columns
                            .entry(e.line)
                            .or_default()
                            .push(hdl_core::ColumnEdit {
                                expanded: e.expanded,
                                original: e.original,
                            });
                    }
                    std::mem::take(&mut unit.text)
                } else {
                    for issue in &unit.issues {
                        input.issues.push(format!("{}: {issue}", path.display()));
                    }
                    text.clone()
                };
                expanded += active.len();
                if expanded > MAX_TOTAL * 2 {
                    return Err(invalid("Preprocessed design too large"));
                }
                preprocessing.push(unit);
                let (doc, _) = Document::<Verilog>::parse_mapped(active, columns)
                    .ok_or_else(|| invalid("SV parse failed"))?;
                if doc.source().has_errors() {
                    input
                        .issues
                        .push(format!("Incomplete syntax: {}", path.display()));
                }
                semantics
                    .add(id, "sv", library, doc.source())
                    .map_err(invalid)?;
                add_sv(&mut graph, id, doc.analysis, &mut index, text);
            }
            Some(Family::Vhdl) => {
                let (doc, _) = Document::<Vhdl>::parse(text.to_owned(), 0)
                    .ok_or_else(|| invalid("VHDL parse failed"))?;
                if doc.source().has_errors() {
                    input
                        .issues
                        .push(format!("Incomplete syntax: {}", path.display()));
                }
                semantics
                    .add(id, "vhdl", library, doc.source())
                    .map_err(invalid)?;
                add_vhdl(&mut graph, id, doc.analysis, &mut index);
            }
            Some(Family::Bsv) => {
                let (doc, _) = Document::<Bsv>::parse(text.to_owned(), 0)
                    .ok_or_else(|| invalid("BSV parse failed"))?;
                if doc.source().has_errors() {
                    input
                        .issues
                        .push(format!("Incomplete syntax: {}", path.display()));
                }
                semantics
                    .add(id, "bsv", library, doc.source())
                    .map_err(invalid)?;
                add_bsv(&mut graph, id, doc.analysis.design, &mut index);
            }
            None => return Err(invalid("Unknown source language")),
        }
        source_issues.extend((first_issue..input.issues.len()).map(|i| (i, id)));
        if graph.nodes.len() + graph.edges.len() > 100_000 {
            return Err(invalid("Design graph too large"));
        }
    }
    graph.resolve(&mut input)?;
    for unit in &preprocessing {
        graph.file_dependencies[unit.source].extend(&unit.includes);
    }
    let headers = preprocessing
        .iter()
        .flat_map(|u| u.includes.iter().map(|i| (u.source, *i)))
        .collect::<Vec<_>>();
    semantics.headers(&headers).map_err(invalid)?;
    let interfaces = index.finish(&graph, &input, &mut semantics)?;
    semantic::bind(&graph, &mut semantics);
    let complete = !input.sources.is_empty()
        && input.issues.is_empty()
        && graph.cycles.is_empty()
        && graph.edges.iter().all(|e| e.state == "resolved");
    let report = Arc::new(Report {
        files,
        source_issues,
        root_uri: uri(editor)?,
        xpr: xpr.map(|p| graph::relative(root, &p)),
        interfaces,
        semantics,
        preprocessing,
        single_unit: ctx.single_unit,
        input,
        bsv_defines,
        source_uris,
        open_versions,
        input_digest,
        snapshot_digest,
        hierarchy: graph,
        completeness: if complete { "complete" } else { "partial" },
    });
    if let Some((cache, key)) = key {
        cache.put(key, report.clone());
    }
    Ok(report)
}

fn node(source: usize, kind: &'static str, name: &str, selection: Range, range: Range) -> Node {
    Node {
        source,
        kind,
        name: name.into(),
        selection,
        range,
        owner: None,
        exported: false,
    }
}
fn add_sv(g: &mut Hierarchy, id: usize, sv: Verilog, index: &mut interfaces::Index, text: &str) {
    for (name, r) in &sv.packages {
        g.nodes.push(node(id, "package", name, *r, *r));
    }
    for (kind, name, r) in &sv.dependencies {
        if *kind == "import" {
            g.edges
                .push(Edge::new(id, None, "import", name.clone(), *r));
        }
    }
    index.banner(id, text, sv.modules.len());
    for m in sv.modules {
        index.sv(g.nodes.len(), &m);
        let from = Some(g.nodes.len());
        g.nodes
            .push(node(id, m.kind, &m.name, m.selection, m.range));
        for i in m.instances {
            index.sv_call(g.edges.len(), &i, i.has_errors || m.conditional_header);
            let mut edge = Edge::new(id, from, "instance", i.target.clone(), i.target_range);
            edge.instance = Some(i.name.clone());
            g.edges.push(edge);
        }
    }
}

fn add_vhdl(g: &mut Hierarchy, id: usize, v: Vhdl, index: &mut interfaces::Index) {
    for (name, r) in &v.packages {
        g.nodes.push(node(id, "package", name, *r, *r));
    }
    for (library, name, r) in &v.imports {
        let mut edge = Edge::new(id, None, "import", name.clone(), *r);
        edge.library = Some(library.clone());
        g.edges.push(edge);
    }
    for entity in &v.entities {
        index.entity(g.nodes.len(), entity);
        let from = Some(g.nodes.len());
        g.nodes.push(node(
            id,
            "entity",
            &entity.name,
            entity.selection,
            entity.range,
        ));
        g.edges.push(Edge::new(
            id,
            from,
            "implementation",
            entity.name.clone(),
            entity.selection,
        ));
    }
    for a in &v.architectures {
        index.architecture(g.nodes.len(), a, &v);
        let from = Some(g.nodes.len());
        let mut n = node(id, "architecture", &a.name, a.selection, a.range);
        n.owner = Some(a.entity.clone());
        g.nodes.push(n);
        for i in &a.instances {
            index.direct(g.edges.len(), i);
            let mut edge = Edge::new(id, from, "entity", i.entity.clone(), i.entity_range);
            edge.library = i.library.clone();
            edge.instance = Some(i.name.clone());
            edge.architecture = i.architecture.clone();
            g.edges.push(edge);
        }
        for call in v.components.iter().filter(|c| c.owner == a.selection) {
            index.component(g.edges.len(), call);
            let mut edge = Edge::new(id, from, "component", call.target.clone(), call.selection);
            edge.instance = Some(call.label.clone());
            g.edges.push(edge);
        }
    }
}

fn add_bsv(
    g: &mut Hierarchy,
    id: usize,
    b: hdl_bsv::design::Design,
    index: &mut interfaces::Index,
) {
    for (name, r) in b.packages {
        g.nodes.push(node(id, "package", &name, r, r));
    }
    for (name, r) in b.imports {
        g.edges.push(Edge::new(id, None, "import", name, r));
    }
    for m in b.modules {
        let from = Some(g.nodes.len());
        let mut n = node(id, "module", &m.name, m.selection, m.range);
        n.exported = m.synthesized;
        n.owner = m.package;
        g.nodes.push(n);
        if let Some((name, r)) = m.foreign {
            index.bvi.insert(g.edges.len(), m.pins);
            g.edges.push(Edge::new(id, from, "bvi", name, r));
        }
        for (label, name, r) in m.instances {
            let mut edge = Edge::new(id, from, "constructor", name, r);
            edge.instance = Some(label);
            g.edges.push(edge);
        }
    }
}

impl Backend {
    pub(super) async fn design(&self, q: Query) -> Result<Arc<Report>> {
        if self.mode != Mode::Unified {
            return Err(Error::method_not_found());
        }
        let _permit = super::tools::SLOTS
            .acquire()
            .await
            .map_err(|_| Error::internal_error())?;
        let project = self.project.lock().await;
        let root = project
            .root(&q.root_uri)
            .ok_or_else(|| Error::invalid_params("Unregistered root"))?;
        let editor = project.editor_root(&root).to_owned();
        let mut ctx = Context {
            cache: Some(self.designs.clone()),
            defines: q.defines,
            single_unit: q.single_unit,
            roots: project.roots.clone(),
            sv: project
                .inputs
                .get(&root)
                .filter(|s| {
                    !s.sources.is_empty()
                        || !s.issues.is_empty()
                        || project.overrides.contains_key(&root)
                })
                .cloned(),
            ..Default::default()
        };
        for (url, d) in &self.verilog.lock().unwrap().docs {
            if !project.saved_sv(url, d) && url.to_file_path().is_ok_and(|p| p.starts_with(&editor))
            {
                ctx.buffers.insert(url.clone(), Buffer::Sv(d.clone()));
            }
        }
        for (url, d) in &self.vhdl.lock().unwrap().docs {
            if !project.saved_vhdl(url, d)
                && url.to_file_path().is_ok_and(|p| p.starts_with(&editor))
            {
                ctx.buffers.insert(url.clone(), Buffer::Vhdl(d.clone()));
            }
        }
        for (url, d) in &self.workspace.lock().unwrap().docs {
            if url.to_file_path().is_ok_and(|p| p.starts_with(&editor)) {
                ctx.buffers.insert(url.clone(), Buffer::Bsv(d.clone()));
            }
        }
        drop(project);
        tokio::task::spawn_blocking(move || {
            build(
                &root,
                &editor,
                q.xpr,
                q.target.as_deref().unwrap_or("design"),
                ctx,
            )
        })
        .await
        .map_err(|_| Error::internal_error())?
        .map_err(|e| Error::invalid_params(e.to_string()))
    }
}

impl Report {
    fn item(&self, id: usize) -> CallHierarchyItem {
        let node = &self.hierarchy.nodes[id];
        let src = &self.input.sources[node.source];
        CallHierarchyItem {
            name: node.name.clone(),
            uri: self.source_uris[node.source].clone(),
            kind: SymbolKind::MODULE,
            range: node.range,
            selection_range: node.selection,
            tags: None,
            detail: Some(format!(
                "{} · {} · {}{}",
                src.language,
                src.library_name(),
                node.kind,
                self.interfaces.detail(&self.hierarchy, id)
            )),
            data: Some(serde_json::json!({"oneHdlDesign":self.snapshot_digest,"node":id})),
        }
    }

    pub(super) fn calls(
        &self,
        item: &CallHierarchyItem,
        incoming: bool,
    ) -> Vec<(CallHierarchyItem, Vec<Range>)> {
        let Some(data) = item.data.as_ref() else {
            return vec![];
        };
        let Some(id) = data["node"].as_u64().and_then(|v| usize::try_from(v).ok()) else {
            return vec![];
        };
        if data["oneHdlDesign"] != self.snapshot_digest
            || id >= self.hierarchy.nodes.len()
            || self.item(id).uri != item.uri
            || self.item(id).selection_range != item.selection_range
        {
            return vec![];
        }
        let mut groups = BTreeMap::<usize, Vec<Range>>::new();
        for edge in &self.hierarchy.edges {
            if let (Some(from), Some(to)) = (edge.from, edge.child()) {
                let (key, other) = if incoming { (to, from) } else { (from, to) };
                if key == id {
                    groups.entry(other).or_default().push(edge.range);
                }
            }
        }
        groups.into_iter().map(|(n, r)| (self.item(n), r)).collect()
    }
}

impl Backend {
    pub(super) async fn mixed_calls(
        &self,
        item: &CallHierarchyItem,
        incoming: bool,
    ) -> Option<Vec<(CallHierarchyItem, Vec<Range>)>> {
        item.data.as_ref()?.get("oneHdlDesign")?;
        let root_uri = self.sv_root(&item.uri)?;
        Some(
            self.design(Query {
                root_uri,
                xpr: None,
                target: None,
                defines: vec![],
                single_unit: false,
            })
            .await
            .map(|r| r.calls(item, incoming))
            .unwrap_or_default(),
        )
    }
    pub(super) async fn mixed_item(
        &self,
        p: &TextDocumentPositionParams,
    ) -> Option<CallHierarchyItem> {
        if self.mode != Mode::Unified {
            return None;
        }
        let url = &p.text_document.uri;
        let root_uri = self.sv_root(url)?;
        let mixed = {
            let project = self.project.lock().await;
            let root = project.root(&root_uri)?;
            project
                .inputs
                .get(&root)
                .is_some_and(|i| i.sources.iter().any(|s| s.origin.starts_with("vivado:")))
                || self
                    .vhdl
                    .lock()
                    .unwrap()
                    .docs
                    .keys()
                    .any(|u| u.as_str().starts_with(root_uri.as_str()))
                || self
                    .workspace
                    .lock()
                    .unwrap()
                    .docs
                    .keys()
                    .any(|u| u.as_str().starts_with(root_uri.as_str()))
                || root.join("bsv.f").is_file()
                || root.join("vhdl.f").is_file()
        };
        if !mixed {
            return None;
        }
        let r = self
            .design(Query {
                root_uri,
                xpr: None,
                target: None,
                defines: vec![],
                single_unit: false,
            })
            .await
            .ok()?;
        let source = r.source_uris.iter().position(|u| u == url)?;
        let at = |range: Range| range.start <= p.position && p.position < range.end;
        let g = &r.hierarchy;
        if let Some(e) = g
            .edges
            .iter()
            .find(|e| e.source == source && e.kind != "implementation" && at(e.range))
        {
            return e.child().map(|id| r.item(id));
        }
        let id = g
            .nodes
            .iter()
            .position(|n| n.source == source && n.kind != "package" && at(n.selection))?;
        Some(r.item(id))
    }
}
