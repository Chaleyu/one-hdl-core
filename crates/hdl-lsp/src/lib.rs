mod editor_map;
pub use editor_map::record as record_source_map;
mod compile;
mod design;
pub use design::{inspect_configured_design, inspect_design};
mod generate;
mod graph;
mod project;
mod publish;
pub use compile::{compile_project, ProjectReport};
mod source_map;
mod tools;
const STRUCTURE_SCHEMA: u32 = 1;
const PROJECT_SCHEMA: u32 = 1;

pub fn capabilities() -> serde_json::Value {
    serde_json::json!({
        "OneHDLSignalTrace":1,"OneHDLCompilerEvidence":1,"OneHDLElaboration":1,"OneHDLSemantics":1,"OneHDLPreprocessor":1,"OneHDLTypes":1,"OneHDLInterfaces":1, "OneHDLDesign":1, "OneHDLCompilerProject": 1, "OneHDLProjectDiagnostics": 1, "OneHDLProjectTool": 1, "OneHDLTools": 1, "OneHDLTcl": 1, "OneHDLVhdl": 1, "OneHDLStructure": STRUCTURE_SCHEMA, "OneHDLProject": PROJECT_SCHEMA,
        "OneHDLGenerate": 1, "OneHDLChisel": 1, "OneHDLSpinalHDL": 1,
        "OneHDLEditorMap": 1, "OneHDLSourceMap": 1, "OneHDLSpinalHDLSourceMap": 1
    })
}
/// Read the same disk snapshot as a standard client, without launching tools.
pub fn inspect(
    root: &std::path::Path,
    changed: &[std::path::PathBuf],
) -> std::io::Result<serde_json::Value> {
    use std::io::Error;
    let root = root.canonicalize()?;
    let (project, index) = disk_project(&root)?;
    let mut changes = vec![];
    for file in changed {
        let path = root.join(file).canonicalize()?;
        if !path.starts_with(&root) || !path.is_file() {
            return Err(Error::other("Change outside project or not a file"));
        }
        changes.push(Url::from_file_path(path).map_err(|_| Error::other("Invalid change path"))?);
    }
    let input = project
        .inputs
        .get(&root)
        .ok_or_else(|| Error::other("Unsupported project root"))?;
    Ok(graph::report(
        &root,
        input,
        &index,
        changes,
        &project.digests(),
        &mut Default::default(),
    ))
}

fn disk_project(root: &std::path::Path) -> std::io::Result<(Project, Workspace<Verilog>)> {
    use std::io::Error;
    let uri = Url::from_directory_path(root).map_err(|_| Error::other("Invalid project root"))?;
    let mut project = Project::new(&InitializeParams {
        workspace_folders: Some(vec![WorkspaceFolder {
            name: "project".into(),
            uri,
        }]),
        ..Default::default()
    });
    project.index_scala = false;
    project.index_vhdl = false;
    project.index_tcl = false;
    let mut index = Workspace::<Verilog>::default();
    let (next, _) = project.scan(&Default::default());
    project.apply(
        next,
        &mut index,
        &mut Workspace::default(),
        &mut Workspace::default(),
        &mut Workspace::default(),
    );
    Ok((project, index))
}

mod sv;
use hdl_bsv::Bsv;
use hdl_core::{Document, Workspace};
use hdl_scala::{navigation as scala_nav, Dialect, Scala};
use hdl_tcl::{navigation as tcl_nav, Tcl};
use hdl_verilog::Verilog;
use hdl_vhdl::{navigation::Index as VhdlIndex, Vhdl};
use project::Project;
use std::sync::{Arc, Mutex};

use tower_lsp::jsonrpc::Result;
use tower_lsp::lsp_types::*;
use tower_lsp::{Client, LanguageServer, LspService, Server};
#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    Bsv,
    Unified,
}

impl Mode {
    fn name(self) -> &'static str {
        match self {
            Self::Bsv => "bsv-lsp",
            Self::Unified => "one-hdl-lsp",
        }
    }
}

#[derive(Clone)]
struct Backend {
    designs: Arc<design::Cache>,
    client: Client,
    publications: Arc<tokio::sync::Mutex<publish::State>>,
    on_save: Arc<std::sync::OnceLock<bool>>,
    mode: Mode,
    versioned_edits: Arc<std::sync::OnceLock<bool>>,
    project: Arc<tokio::sync::Mutex<Project>>,
    verilog: Arc<Mutex<Workspace<Verilog>>>,
    workspace: Arc<Mutex<Workspace<Bsv>>>,
    scala: Arc<Mutex<Workspace<Scala>>>,
    vhdl: Arc<Mutex<Workspace<Vhdl>>>,
    tcl: Arc<Mutex<Workspace<Tcl>>>,
}

impl Backend {
    async fn project_view(&self, q: graph::Query) -> Result<serde_json::Value> {
        let mut project = self.project.clone().lock_owned().await;
        let root = project
            .root(&q.root_uri)
            .ok_or_else(|| tower_lsp::jsonrpc::Error::invalid_params("Unregistered root"))?;
        if let Some(input) = q.input {
            if input.schema != PROJECT_SCHEMA
                || !matches!(input.target.as_str(), "design" | "simulation")
                || input.sources.len() > 10000
                || project
                    .overrides
                    .get(&root)
                    .is_some_and(|old| old.revision >= input.revision)
            {
                return Err(tower_lsp::jsonrpc::Error::invalid_params(
                    "Unsupported or stale project input",
                ));
            }
            if let Some(key) = self.sv_root(&q.root_uri) {
                self.invalidate(&key, hdl_tools::Family::Verilog).await;
            }
            let path = root.clone();
            let changed = q.changed.iter().cloned().collect();
            let index = self.verilog.clone();
            let scala = self.scala.clone();
            let vhdl = self.vhdl.clone();
            let tcl = self.tcl.clone();
            project = tokio::task::spawn_blocking(move || {
                project.overrides.insert(path, input);
                let (next, _) = project.scan(&changed);
                project.apply(
                    next,
                    &mut index.lock().unwrap(),
                    &mut scala.lock().unwrap(),
                    &mut vhdl.lock().unwrap(),
                    &mut tcl.lock().unwrap(),
                );
                project
            })
            .await
            .map_err(|_| tower_lsp::jsonrpc::Error::internal_error())?;
        }
        let input = project
            .inputs
            .get(&root)
            .cloned()
            .ok_or_else(tower_lsp::jsonrpc::Error::invalid_request)?;
        let disk = project.digests();
        let snapshot = self.verilog.lock().unwrap().snapshot();
        tokio::task::spawn_blocking(move || {
            let editor_root = project.editor_root(&root).to_owned();
            let cache = project.caches.entry(root.clone()).or_default();
            graph::report(&editor_root, &input, &snapshot, q.changed, &disk, cache)
        })
        .await
        .map_err(|_| tower_lsp::jsonrpc::Error::internal_error())
    }
    async fn generate(&self, params: generate::Request) -> Result<serde_json::Value> {
        generate::preview(&self.verilog.lock().unwrap(), params)
    }

    async fn source_map(&self, q: source_map::Request) -> Result<serde_json::Value> {
        let verilog = self.verilog.lock().unwrap();
        let scala = self.scala.lock().unwrap();
        source_map::query(&scala, &verilog, q)
    }

    async fn tcl_view(&self, params: TextDocumentIdentifier) -> Result<serde_json::Value> {
        let w = self.tcl.lock().unwrap();
        let uri = params.uri;
        let Some(doc) = w.docs.get(&uri) else {
            return Ok(serde_json::Value::Null);
        };
        let data = &doc.analysis;
        let files = data
            .commands
            .iter()
            .filter(|c| matches!(c.name.as_str(), "source" | "read_xdc"))
            .map(|c| {
                serde_json::json!({"selection":c.selection,
                "definition":tcl_nav::script_target(&w,&uri,c)})
            })
            .collect::<Vec<_>>();
        Ok(
            serde_json::json!({"schema":1,"uri":uri,"version":doc.version(),
            "language":if data.is_xdc(&uri){"xdc"}else{"tcl"},
            "hasErrors":doc.source().has_errors(),"procedures":data.procedures,
            "commands":data.commands,"constraints":data.constraints,"files":files}),
        )
    }

    async fn vhdl_view(&self, params: TextDocumentIdentifier) -> Result<serde_json::Value> {
        let w = self.vhdl.lock().unwrap();
        let uri = params.uri;
        let Some(doc) = w.docs.get(&uri) else {
            return Ok(serde_json::Value::Null);
        };
        let index = VhdlIndex::new(&w, &uri);
        let mut edges = vec![];
        for a in &doc.analysis.architectures {
            for i in &a.instances {
                edges.push(serde_json::json!({
                    "owner":a.name,"ownerEntity":a.entity,"instance":i.name,"selection":i.selection,
                    "definition":index.instance_definition(i),
                    "architectureCandidates":index.architecture_candidates(i)
                }));
            }
        }
        Ok(
            serde_json::json!({"schema":1,"uri":uri,"version":doc.version(),
            "hasErrors":doc.source().has_errors(),"entities":doc.analysis.entities,
            "architectures":doc.analysis.architectures,"edges":edges}),
        )
    }

    async fn chisel_view(&self, params: TextDocumentIdentifier) -> Result<serde_json::Value> {
        Ok(self.hardware_view(params, Dialect::Chisel))
    }

    async fn spinal_view(&self, params: TextDocumentIdentifier) -> Result<serde_json::Value> {
        Ok(self.hardware_view(params, Dialect::SpinalHdl))
    }

    fn hardware_view(&self, params: TextDocumentIdentifier, dialect: Dialect) -> serde_json::Value {
        let w = self.scala.lock().unwrap();
        let Some(doc) = w.docs.get(&params.uri) else {
            return serde_json::Value::Null;
        };
        let data = &doc.analysis;
        let mut edges = vec![];
        let components: Vec<_> = data
            .components
            .iter()
            .filter(|m| m.dialect == dialect)
            .collect();
        for m in &components {
            for f in m.members.iter().filter(|f| f.kind == "instance") {
                let target = f
                    .target
                    .as_deref()
                    .and_then(|name| scala_nav::resolve_for(&w, &params.uri, name, dialect))
                    .filter(|(_, decl)| decl.kind == "module")
                    .map(|(uri, decl)| Location::new(uri.clone(), decl.selection));
                edges.push(serde_json::json!({
                    "owner": m.name, "instance": f.name, "target": f.target,
                    "targetRange": f.target_range, "definition": target
                }));
            }
        }
        serde_json::json!({
            "schema": 1, "uri": params.uri, "version": doc.version(),
            "hasErrors": doc.source().has_errors(), "package": data.package,
            "components": components, "edges": edges
        })
    }

    async fn structure(&self, params: TextDocumentIdentifier) -> Result<serde_json::Value> {
        let snapshot = self.verilog.lock().unwrap().docs.get(&params.uri).cloned();
        let Some(doc) = snapshot else {
            return Ok(serde_json::Value::Null);
        };
        Ok(serde_json::json!({
            "schema": STRUCTURE_SCHEMA, "version": doc.version(), "uri": params.uri,
            "hasErrors": doc.source().has_errors(), "modules": doc.analysis.modules.iter().filter(|m|m.kind=="module").map(sv::structure).collect::<Vec<_>>(),
            "interfaces": doc.analysis.modules.iter().filter(|m|m.kind=="interface").map(sv::structure).collect::<Vec<_>>()
        }))
    }

    async fn refresh(&self, changed: Vec<Url>) {
        let project = self.project.clone().lock_owned().await;
        let result = tokio::task::spawn_blocking(move || {
            let (next, warnings) = project.scan(&changed.into_iter().collect());
            (project, next, warnings)
        })
        .await;
        let Ok((mut project, next, warnings)) = result else {
            self.client
                .log_message(MessageType::ERROR, "Project indexing failed")
                .await;
            return;
        };
        project.apply(
            next,
            &mut self.verilog.lock().unwrap(),
            &mut self.scala.lock().unwrap(),
            &mut self.vhdl.lock().unwrap(),
            &mut self.tcl.lock().unwrap(),
        );
        drop(project);
        if !warnings.is_empty() {
            self.client
                .log_message(
                    MessageType::WARNING,
                    format!(
                        "{} indexing warnings. First: {}",
                        warnings.len(),
                        warnings[0]
                    ),
                )
                .await;
        }
    }

    fn snapshot(&self, uri: &Url) -> Option<Arc<Document<Bsv>>> {
        self.workspace.lock().unwrap().docs.get(uri).cloned()
    }

    async fn update<A: hdl_core::Analysis + Send + Sync>(
        &self,
        store: &Mutex<Workspace<A>>,
        uri: Url,
        result: Option<(Document<A>, Vec<Diagnostic>)>,
        opening: bool,
    ) {
        let Some((doc, diagnostics)) = result else {
            return;
        };
        let version = doc.version();
        {
            let mut workspace = store.lock().unwrap();
            if !opening
                && workspace
                    .docs
                    .get(&uri)
                    .is_some_and(|d| d.version() >= doc.version())
            {
                return;
            }
            workspace.insert(uri.clone(), doc);
        }
        if A::DIALECT != <Tcl as hdl_core::Analysis>::DIALECT && self.on_save.get() == Some(&true) {
            self.syntax(&uri, Some((version, diagnostics.clone())))
                .await;
        }
        self.client
            .publish_diagnostics(uri, diagnostics, Some(version))
            .await;
    }
}

#[tower_lsp::async_trait]
impl LanguageServer for Backend {
    async fn initialize(&self, params: InitializeParams) -> Result<InitializeResult> {
        self.versioned_edits.get_or_init(|| {
            params
                .capabilities
                .workspace
                .as_ref()
                .and_then(|w| w.workspace_edit.as_ref())
                .and_then(|edit| edit.document_changes)
                .unwrap_or(false)
        });
        let mut roots: Vec<_> = params
            .workspace_folders
            .iter()
            .flatten()
            .map(|folder| folder.uri.clone())
            .collect();
        if roots.is_empty() {
            roots.extend(params.root_uri.iter().cloned());
        }
        self.workspace.lock().unwrap().set_roots(roots.clone());
        self.scala.lock().unwrap().set_roots(roots.clone());
        self.vhdl.lock().unwrap().set_roots(roots.clone());
        self.tcl.lock().unwrap().set_roots(roots.clone());
        self.verilog.lock().unwrap().set_roots(roots);
        if self.mode == Mode::Unified {
            *self.project.lock().await = Project::new(&params);
            self.refresh(vec![]).await;
        }
        let save = self.mode == Mode::Unified
            && self
                .publications
                .lock()
                .await
                .configure(params.initialization_options.as_ref());
        let _ = self.on_save.set(save);
        Ok(InitializeResult {
            capabilities: ServerCapabilities {
                experimental: (self.mode == Mode::Unified).then(capabilities),
                text_document_sync: Some(if save {
                    TextDocumentSyncCapability::Options(TextDocumentSyncOptions {
                        open_close: Some(true),
                        change: Some(TextDocumentSyncKind::INCREMENTAL),
                        save: Some(TextDocumentSyncSaveOptions::Supported(true)),
                        ..Default::default()
                    })
                } else {
                    TextDocumentSyncCapability::Kind(TextDocumentSyncKind::INCREMENTAL)
                }),
                workspace_symbol_provider: (self.mode == Mode::Unified)
                    .then_some(OneOf::Left(true)),
                document_symbol_provider: Some(OneOf::Left(true)),
                completion_provider: Some(CompletionOptions {
                    resolve_provider: Some(false),
                    trigger_characters: Some(if self.mode == Mode::Unified {
                        vec![".".into(), "#".into(), "[".into(), "-".into()]
                    } else {
                        vec![".".into(), "#".into()]
                    }),
                    ..Default::default()
                }),
                hover_provider: Some(HoverProviderCapability::Simple(true)),
                implementation_provider: (self.mode == Mode::Unified)
                    .then_some(ImplementationProviderCapability::Simple(true)),
                definition_provider: Some(OneOf::Left(true)),
                references_provider: (self.mode == Mode::Unified).then_some(OneOf::Left(true)),
                code_action_provider: (self.mode == Mode::Unified)
                    .then_some(CodeActionProviderCapability::Simple(true)),
                call_hierarchy_provider: (self.mode == Mode::Unified)
                    .then_some(CallHierarchyServerCapability::Simple(true)),
                ..Default::default()
            },
            server_info: Some(ServerInfo {
                name: self.mode.name().into(),
                version: Some(env!("CARGO_PKG_VERSION").to_string()),
            }),
        })
    }

    async fn initialized(&self, _: InitializedParams) {
        if self.project.lock().await.watch {
            let watchers: Vec<_> = [
                "v",
                "vh",
                "vl",
                "sv",
                "svh",
                "f",
                "scala",
                "[xX][pP][rR]",
                "bsv",
                "[bB][sS][vV]",
                "vhd",
                "vhdl",
                "tcl",
                "xdc",
                "[tT][cC][lL]",
                "[xX][dD][cC]",
                "[vV][hH][dD]",
                "[vV][hH][dD][lL]",
            ]
            .iter()
            .map(|ext| serde_json::json!({"globPattern":format!("**/*.{ext}")}))
            .collect();
            let registration = Registration {
                id: "one-hdl-files".into(),
                method: "workspace/didChangeWatchedFiles".into(),
                register_options: Some(serde_json::json!({"watchers":watchers})),
            };
            if self
                .client
                .register_capability(vec![registration])
                .await
                .is_err()
            {
                self.client
                    .log_message(MessageType::WARNING, "Client declined HDL file watching")
                    .await;
            }
        }
        self.client
            .log_message(MessageType::INFO, format!("{} ready", self.mode.name()))
            .await;
    }

    async fn shutdown(&self) -> Result<()> {
        self.publications.lock().await.stop();
        Ok(())
    }

    async fn did_open(&self, params: DidOpenTextDocumentParams) {
        let d = params.text_document;
        let language = d.language_id.to_ascii_lowercase();
        let suffix = d.uri.path().rsplit('.').next().unwrap_or("");
        if self.mode == Mode::Unified
            && (matches!(language.as_str(), "tcl" | "xdc") || hdl_tcl::extension(suffix))
        {
            let mut parsed = Document::<Tcl>::parse(d.text, d.version);
            if let Some((doc, _)) = &mut parsed {
                doc.analysis.xdc = language == "xdc";
            }
            self.update(&self.tcl, d.uri, parsed, true).await;
        } else if self.mode == Mode::Unified && (language == "vhdl" || hdl_vhdl::extension(suffix))
        {
            self.update(&self.vhdl, d.uri, Document::parse(d.text, d.version), true)
                .await;
        } else if self.mode == Mode::Unified && (language == "scala" || suffix == "scala") {
            // Metals owns Scala diagnostics. Index snapshots without publishing them.
            if let Some((doc, _)) = Document::parse(d.text, d.version) {
                self.scala.lock().unwrap().insert(d.uri, doc);
            }
        } else if self.mode == Mode::Unified && sv::supports(&d) {
            self.update(
                &self.verilog,
                d.uri,
                Document::parse(d.text, d.version),
                true,
            )
            .await;
        } else if self.mode == Mode::Bsv
            || suffix.eq_ignore_ascii_case("bsv")
            || matches!(
                language.as_str(),
                "bsv" | "bluespec" | "bluespec systemverilog"
            )
        {
            self.update(
                &self.workspace,
                d.uri,
                Document::parse(d.text, d.version),
                true,
            )
            .await;
        }
    }

    async fn did_change(&self, params: DidChangeTextDocumentParams) {
        let d = params.text_document;
        let tcl = self.tcl.lock().unwrap().docs.get(&d.uri).cloned();
        if let Some(old) = tcl {
            let mut parsed = old.change(params.content_changes, d.version);
            if let Some((doc, _)) = &mut parsed {
                doc.analysis.xdc = old.analysis.xdc;
            }
            self.update(&self.tcl, d.uri, parsed, false).await;
            return;
        }
        let vhdl = self.vhdl.lock().unwrap().docs.get(&d.uri).cloned();
        if let Some(old) = vhdl {
            self.update(
                &self.vhdl,
                d.uri,
                old.change(params.content_changes, d.version),
                false,
            )
            .await;
            return;
        }
        let scala = self.scala.lock().unwrap().docs.get(&d.uri).cloned();
        if let Some(old) = scala {
            if let Some((doc, _)) = old.change(params.content_changes, d.version) {
                let mut store = self.scala.lock().unwrap();
                if store
                    .docs
                    .get(&d.uri)
                    .is_some_and(|current| Arc::ptr_eq(current, &old))
                {
                    store.insert(d.uri, doc);
                }
            }
        } else if let Some(old) = self.snapshot(&d.uri) {
            self.update(
                &self.workspace,
                d.uri,
                old.change(params.content_changes, d.version),
                false,
            )
            .await;
        } else {
            let old = self.verilog.lock().unwrap().docs.get(&d.uri).cloned();
            if let Some(old) = old {
                self.update(
                    &self.verilog,
                    d.uri,
                    old.change(params.content_changes, d.version),
                    false,
                )
                .await;
            }
        }
    }

    async fn did_close(&self, params: DidCloseTextDocumentParams) {
        let uri = params.text_document.uri;
        let is_scala = self.scala.lock().unwrap().docs.contains_key(&uri);
        let is_bsv = self.snapshot(&uri).is_some();
        let is_vhdl = self.vhdl.lock().unwrap().docs.contains_key(&uri);
        let is_tcl = self.tcl.lock().unwrap().docs.contains_key(&uri);
        if !is_tcl
            && !is_scala
            && !is_bsv
            && !is_vhdl
            && !self.verilog.lock().unwrap().docs.contains_key(&uri)
        {
            return;
        }
        if !(is_scala || is_tcl) {
            self.syntax(&uri, None).await;
        }
        self.workspace.lock().unwrap().remove(&uri);
        if self.mode == Mode::Unified {
            let modified = self.project.lock().await.restore(
                &uri,
                &mut self.verilog.lock().unwrap(),
                &mut self.scala.lock().unwrap(),
                &mut self.vhdl.lock().unwrap(),
                &mut self.tcl.lock().unwrap(),
            );
            if modified {
                self.refresh(vec![uri.clone()]).await;
            }
        }
        if !is_scala {
            self.client.publish_diagnostics(uri, vec![], None).await;
        }
    }

    async fn did_save(&self, params: DidSaveTextDocumentParams) {
        self.saved(params.text_document.uri).await;
    }

    async fn did_change_watched_files(&self, params: DidChangeWatchedFilesParams) {
        if self.mode == Mode::Unified {
            if self.on_save.get() == Some(&true) {
                for item in &params.changes {
                    if let Some(root) = self.sv_root(&item.uri) {
                        self.watched(&root, &item.uri).await;
                    }
                }
            }
            self.refresh(params.changes.into_iter().map(|c| c.uri).collect())
                .await;
        }
    }

    #[allow(deprecated)]
    async fn symbol(
        &self,
        params: WorkspaceSymbolParams,
    ) -> Result<Option<Vec<SymbolInformation>>> {
        let query = params.query.to_lowercase();
        let index = self.verilog.lock().unwrap();
        let mut results = vec![];
        for (name, files) in &index.names {
            if !name.to_lowercase().contains(&query) {
                continue;
            }
            for (uri, range) in files {
                results.push(SymbolInformation {
                    name: name.clone(),
                    kind: index.docs[uri]
                        .symbols
                        .iter()
                        .find(|s| s.selection_range == *range)
                        .map_or(SymbolKind::MODULE, |s| s.kind),
                    location: Location::new(uri.clone(), *range),
                    container_name: None,
                    tags: None,
                    deprecated: None,
                });
            }
        }
        drop(index);
        fn append_symbols<A: hdl_core::Analysis>(
            index: &Workspace<A>,
            query: &str,
            results: &mut Vec<SymbolInformation>,
        ) {
            for (name, files) in &index.names {
                if !name.to_lowercase().contains(query) {
                    continue;
                }
                for uri in files.keys() {
                    for symbol in index.docs[uri].symbols.iter().filter(|s| s.name == *name) {
                        results.push(SymbolInformation {
                            name: name.clone(),
                            kind: symbol.kind,
                            location: Location::new(uri.clone(), symbol.selection_range),
                            container_name: None,
                            tags: None,
                            deprecated: None,
                        });
                    }
                }
            }
        }
        append_symbols(&self.scala.lock().unwrap(), &query, &mut results);
        append_symbols(&self.vhdl.lock().unwrap(), &query, &mut results);
        append_symbols(&self.tcl.lock().unwrap(), &query, &mut results);
        Ok(Some(results))
    }

    async fn document_symbol(
        &self,
        params: DocumentSymbolParams,
    ) -> Result<Option<DocumentSymbolResponse>> {
        if let Some(doc) = self
            .verilog
            .lock()
            .unwrap()
            .docs
            .get(&params.text_document.uri)
        {
            return Ok(Some(DocumentSymbolResponse::Nested(sv::symbols(doc))));
        }
        if let Some(doc) = self.tcl.lock().unwrap().docs.get(&params.text_document.uri) {
            return Ok(Some(DocumentSymbolResponse::Nested(doc.symbols.clone())));
        }
        if let Some(doc) = self
            .vhdl
            .lock()
            .unwrap()
            .docs
            .get(&params.text_document.uri)
        {
            return Ok(Some(DocumentSymbolResponse::Nested(doc.symbols.clone())));
        }
        if let Some(doc) = self
            .scala
            .lock()
            .unwrap()
            .docs
            .get(&params.text_document.uri)
        {
            return Ok(Some(DocumentSymbolResponse::Nested(doc.symbols.clone())));
        }
        Ok(self
            .snapshot(&params.text_document.uri)
            .map(|doc| DocumentSymbolResponse::Nested(doc.symbols.clone())))
    }

    async fn completion(&self, params: CompletionParams) -> Result<Option<CompletionResponse>> {
        let p = params.text_document_position;
        {
            let tcl = self.tcl.lock().unwrap();
            if tcl.docs.contains_key(&p.text_document.uri) {
                return Ok(tcl_nav::completion(&tcl, &p).map(CompletionResponse::Array));
            }
        }
        // These two triggers are useful only for Tcl commands and options.
        if matches!(
            params
                .context
                .as_ref()
                .and_then(|ctx| ctx.trigger_character.as_deref()),
            Some("[" | "-")
        ) {
            return Ok(None);
        }
        {
            let uri = &p.text_document.uri;
            let vhdl = self.vhdl.lock().unwrap();
            if let Some(doc) = vhdl.docs.get(uri) {
                let index = VhdlIndex::new(&vhdl, uri);
                return Ok(doc
                    .source()
                    .line_prefix(p.position)
                    .and_then(|s| index.completions(s))
                    .map(CompletionResponse::Array));
            }
        }
        {
            let scala = self.scala.lock().unwrap();
            if scala.docs.contains_key(&p.text_document.uri) {
                return Ok(scala_nav::completion(&scala, &p).map(CompletionResponse::Array));
            }
        }
        {
            let bsv = self.workspace.lock().unwrap();
            if bsv.docs.contains_key(&p.text_document.uri) {
                return Ok(Some(CompletionResponse::Array(hdl_bsv::completions(&bsv))));
            }
        }
        Ok(sv::completion(&self.verilog.lock().unwrap(), &p).map(CompletionResponse::Array))
    }

    async fn hover(&self, params: HoverParams) -> Result<Option<Hover>> {
        let p = params.text_document_position_params;
        {
            let tcl = self.tcl.lock().unwrap();
            if tcl.docs.contains_key(&p.text_document.uri) {
                return Ok(tcl_nav::hover(&tcl, &p));
            }
        }
        {
            let uri = &p.text_document.uri;
            let vhdl = self.vhdl.lock().unwrap();
            if vhdl.docs.contains_key(uri) {
                let index = VhdlIndex::new(&vhdl, uri);
                return Ok(index.hover(&vhdl, &p));
            }
        }
        {
            let scala = self.scala.lock().unwrap();
            if scala.docs.contains_key(&p.text_document.uri) {
                return Ok(scala_nav::hover(&scala, &p));
            }
        }
        let Some(snapshot) = self.snapshot(&p.text_document.uri) else {
            return Ok(sv::hover(&self.verilog.lock().unwrap(), &p));
        };
        Ok(
            hdl_bsv::documentation(&snapshot, p.position).map(|(range, value)| Hover {
                contents: HoverContents::Markup(MarkupContent {
                    kind: MarkupKind::Markdown,
                    value,
                }),
                range: Some(range),
            }),
        )
    }

    async fn goto_implementation(
        &self,
        params: request::GotoImplementationParams,
    ) -> Result<Option<request::GotoImplementationResponse>> {
        if self.mode != Mode::Unified {
            return Ok(None);
        }
        let p = params.text_document_position_params;
        let sv = self.verilog.lock().unwrap().snapshot();
        let scala = self.scala.lock().unwrap().snapshot();
        let result = tokio::task::spawn_blocking(move || editor_map::implementations(scala, sv, p))
            .await
            .map_err(|_| tower_lsp::jsonrpc::Error::internal_error())?;
        Ok(result
            .filter(|hits| !hits.is_empty())
            .map(GotoDefinitionResponse::Array))
    }

    async fn goto_definition(
        &self,
        params: GotoDefinitionParams,
    ) -> Result<Option<GotoDefinitionResponse>> {
        let p = params.text_document_position_params;
        {
            let tcl = self.tcl.lock().unwrap();
            if tcl.docs.contains_key(&p.text_document.uri) {
                return Ok(tcl_nav::definition(&tcl, &p).map(GotoDefinitionResponse::Scalar));
            }
        }
        {
            let uri = &p.text_document.uri;
            let vhdl = self.vhdl.lock().unwrap();
            if vhdl.docs.contains_key(uri) {
                let index = VhdlIndex::new(&vhdl, uri);
                return Ok(index.definition(&p).map(GotoDefinitionResponse::Scalar));
            }
        }
        {
            let scala = self.scala.lock().unwrap();
            if scala.docs.contains_key(&p.text_document.uri) {
                return Ok(scala_nav::definition(&scala, &p).map(GotoDefinitionResponse::Scalar));
            }
        }
        let uri = &p.text_document.uri;
        {
            let bsv = self.workspace.lock().unwrap();
            if bsv.docs.contains_key(uri) {
                return Ok(
                    hdl_bsv::definition(&bsv, uri, p.position).map(GotoDefinitionResponse::Scalar)
                );
            }
        }
        Ok(sv::definition(&self.verilog.lock().unwrap(), &p).map(GotoDefinitionResponse::Scalar))
    }

    async fn references(&self, params: ReferenceParams) -> Result<Option<Vec<Location>>> {
        {
            let tcl = self.tcl.lock().unwrap();
            if tcl
                .docs
                .contains_key(&params.text_document_position.text_document.uri)
            {
                return Ok(tcl_nav::references(&tcl, &params));
            }
        }
        {
            let uri = &params.text_document_position.text_document.uri;
            let vhdl = self.vhdl.lock().unwrap();
            if vhdl.docs.contains_key(uri) {
                let index = VhdlIndex::new(&vhdl, uri);
                return Ok(index.references(&params));
            }
        }
        {
            let scala = self.scala.lock().unwrap();
            if scala
                .docs
                .contains_key(&params.text_document_position.text_document.uri)
            {
                return Ok(scala_nav::references(&scala, &params));
            }
        }
        Ok(sv::references(&self.verilog.lock().unwrap(), params))
    }
    async fn code_action(&self, params: CodeActionParams) -> Result<Option<CodeActionResponse>> {
        Ok(sv::connect_ports(
            &self.verilog.lock().unwrap(),
            params,
            self.versioned_edits.get() == Some(&true),
        )
        .map(|action| vec![CodeActionOrCommand::CodeAction(action)]))
    }
    async fn prepare_call_hierarchy(
        &self,
        params: CallHierarchyPrepareParams,
    ) -> Result<Option<Vec<CallHierarchyItem>>> {
        {
            let scala = self.scala.lock().unwrap();
            if scala
                .docs
                .contains_key(&params.text_document_position_params.text_document.uri)
            {
                return Ok(
                    scala_nav::prepare(&scala, &params.text_document_position_params)
                        .map(|i| vec![i]),
                );
            }
        }
        if let Some(item) = self.mixed_item(&params.text_document_position_params).await {
            return Ok(Some(vec![item]));
        }
        Ok(sv::prepare(
            &self.verilog.lock().unwrap(),
            &params.text_document_position_params,
        )
        .map(|i| vec![i]))
    }
    async fn incoming_calls(
        &self,
        params: CallHierarchyIncomingCallsParams,
    ) -> Result<Option<Vec<CallHierarchyIncomingCall>>> {
        {
            let scala = self.scala.lock().unwrap();
            if scala.docs.contains_key(&params.item.uri) {
                return Ok(Some(scala_nav::incoming(&scala, &params.item)));
            }
        }
        if let Some(calls) = self.mixed_calls(&params.item, true).await {
            return Ok(Some(
                calls
                    .into_iter()
                    .map(|(from, from_ranges)| CallHierarchyIncomingCall { from, from_ranges })
                    .collect(),
            ));
        }
        Ok(Some(sv::incoming(
            &self.verilog.lock().unwrap(),
            params.item,
        )))
    }
    async fn outgoing_calls(
        &self,
        params: CallHierarchyOutgoingCallsParams,
    ) -> Result<Option<Vec<CallHierarchyOutgoingCall>>> {
        {
            let scala = self.scala.lock().unwrap();
            if scala.docs.contains_key(&params.item.uri) {
                return Ok(Some(scala_nav::outgoing(&scala, &params.item)));
            }
        }
        if let Some(calls) = self.mixed_calls(&params.item, false).await {
            return Ok(Some(
                calls
                    .into_iter()
                    .map(|(to, from_ranges)| CallHierarchyOutgoingCall { to, from_ranges })
                    .collect(),
            ));
        }
        Ok(Some(sv::outgoing(
            &self.verilog.lock().unwrap(),
            params.item,
        )))
    }
}

#[tokio::main]
pub async fn serve(mode: Mode) {
    let stdin = tokio::io::stdin();
    let stdout = tokio::io::stdout();
    let (service, socket) = LspService::build(move |client| Backend {
        designs: Default::default(),
        mode,
        publications: Default::default(),
        on_save: Default::default(),
        versioned_edits: Default::default(),
        project: Default::default(),
        verilog: Default::default(),
        client,
        workspace: Default::default(),
        scala: Default::default(),
        vhdl: Default::default(),
        tcl: Default::default(),
    })
    .custom_method("OneHDL/tools", Backend::list_tools)
    .custom_method("OneHDL/tool", Backend::run_tool)
    .custom_method("OneHDL/design", Backend::design)
    .custom_method("OneHDL/signalTrace", Backend::signal_trace)
    .custom_method("OneHDL/signalDrivers", Backend::signal_drivers)
    .custom_method("OneHDL/signalLoads", Backend::signal_loads)
    .custom_method("OneHDL/compilerEvidence", Backend::compiler_evidence)
    .custom_method("OneHDL/semantic", Backend::semantic)
    .custom_method("OneHDL/compilerProject", Backend::compiler_project)
    .custom_method("OneHDL/projectTool", Backend::project_tool)
    .custom_method("OneHDL/sourceMap", Backend::source_map)
    .custom_method("OneHDL/tcl", Backend::tcl_view)
    .custom_method("OneHDL/vhdl", Backend::vhdl_view)
    .custom_method("OneHDL/chisel", Backend::chisel_view)
    .custom_method("OneHDL/spinalhdl", Backend::spinal_view)
    .custom_method("OneHDL/project", Backend::project_view)
    .custom_method("OneHDL/generate", Backend::generate)
    .custom_method("OneHDL/structure", Backend::structure)
    .finish();
    Server::new(stdin, stdout, socket).serve(service).await;
}
