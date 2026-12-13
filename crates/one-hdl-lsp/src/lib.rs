mod bsv;
mod graph;
mod project;
const STRUCTURE_SCHEMA: u32 = 1;
const PROJECT_SCHEMA: u32 = 1;

pub fn capabilities() -> serde_json::Value {
    serde_json::json!({"OneHDLStructure":STRUCTURE_SCHEMA,"OneHDLProject":PROJECT_SCHEMA})
}
/// Read the same disk snapshot as a standard client, without launching tools.
pub fn inspect(
    root: &std::path::Path,
    changed: &[std::path::PathBuf],
) -> std::io::Result<serde_json::Value> {
    use std::io::Error;
    let root = root.canonicalize()?;
    let uri = Url::from_directory_path(&root).map_err(|_| Error::other("Invalid project root"))?;
    let mut project = Project::new(&InitializeParams {
        workspace_folders: Some(vec![WorkspaceFolder {
            name: "project".into(),
            uri,
        }]),
        ..Default::default()
    });
    let mut changes = vec![];
    for file in changed {
        let path = root.join(file).canonicalize()?;
        if !path.starts_with(&root) || !path.is_file() {
            return Err(Error::other("Change outside project or not a file"));
        }
        changes.push(Url::from_file_path(path).map_err(|_| Error::other("Invalid change path"))?);
    }
    let mut index = Workspace::<Verilog>::default();
    let (next, _) = project.scan(&Default::default());
    project.apply(next, &mut index);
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

mod sv;
use bsv::Bsv;
use hdl_core::{Document, Workspace};
use hdl_verilog::Verilog;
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
    client: Client,
    mode: Mode,
    project: Arc<tokio::sync::Mutex<Project>>,
    verilog: Arc<Mutex<Workspace<Verilog>>>,
    workspace: Arc<Mutex<Workspace<Bsv>>>,
}

fn keyword_docs(word: &str) -> Option<&'static str> {
    match word {
        "package" | "endpackage" => {
            Some("BSV package declaration. A package groups types, functions and modules.")
        }
        "module" | "endmodule" => {
            Some("BSV module: a hardware module with an interface and rules/methods.")
        }
        "interface" | "endinterface" => {
            Some("BSV interface: a collection of methods exposed by a module.")
        }
        "method" | "endmethod" => Some("BSV method definition or interface method declaration."),
        "rule" | "endrule" => Some("BSV rule: an atomic state transition guarded by a condition."),
        "typeclass" | "endtypeclass" => Some("BSV typeclass declaration."),
        "instance" | "endinstance" => Some("BSV typeclass instance."),
        "typedef" => Some("BSV type synonym declaration."),
        "function" | "endfunction" => Some("BSV function."),
        "if" | "else" => Some("BSV conditional statement."),
        "case" | "endcase" => Some("BSV case statement."),
        "for" | "while" => Some("BSV loop statement."),
        "begin" | "end" => Some("BSV begin/end block."),
        "return" => Some("Return from a BSV function or method."),
        "let" => Some("Local binding."),
        "parameter" => Some("Module parameter or type parameter."),
        "UInt" | "Int" | "Bit" | "Integer" => Some("BSV numeric type."),
        "Action" => Some("BSV Action type: a method with no return value."),
        "ActionValue" => {
            Some("BSV ActionValue#(t): a method returning a value and performing an action.")
        }
        "Reg" | "Wire" => Some("BSV state element type."),
        "Bool" => Some("BSV boolean type."),
        "String" => Some("BSV string type."),
        "void" => Some("No return value."),
        _ => None,
    }
}

const KEYWORDS: &[&str] = &[
    "package",
    "endpackage",
    "module",
    "endmodule",
    "interface",
    "endinterface",
    "typeclass",
    "endtypeclass",
    "instance",
    "endinstance",
    "import",
    "export",
    "typedef",
    "function",
    "endfunction",
    "method",
    "endmethod",
    "rule",
    "endrule",
    "if",
    "else",
    "case",
    "endcase",
    "default",
    "for",
    "while",
    "begin",
    "end",
    "return",
    "let",
    "parameter",
];

const TYPES: &[&str] = &[
    "bit",
    "int",
    "Integer",
    "Bool",
    "String",
    "void",
    "Action",
    "ActionValue",
    "UInt",
    "Int",
    "Bit",
    "Reg",
    "Wire",
    "Vector",
    "Maybe",
    "Tuple2",
];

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
            let path = root.clone();
            let changed = q.changed.iter().cloned().collect();
            let index = self.verilog.clone();
            project = tokio::task::spawn_blocking(move || {
                project.overrides.insert(path, input);
                let (next, _) = project.scan(&changed);
                project.apply(next, &mut index.lock().unwrap());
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
            let cache = project.caches.entry(root.clone()).or_default();
            graph::report(&root, &input, &snapshot, q.changed, &disk, cache)
        })
        .await
        .map_err(|_| tower_lsp::jsonrpc::Error::internal_error())
    }
    async fn structure(&self, params: TextDocumentIdentifier) -> Result<serde_json::Value> {
        let snapshot = self.verilog.lock().unwrap().docs.get(&params.uri).cloned();
        let Some(doc) = snapshot else {
            return Ok(serde_json::Value::Null);
        };
        Ok(serde_json::json!({
            "schema": STRUCTURE_SCHEMA, "version": doc.version(), "uri": params.uri,
            "hasErrors": doc.source().has_errors(), "modules": doc.analysis.modules.iter().filter(|m|m.kind=="module").collect::<Vec<_>>(),
            "interfaces": doc.analysis.modules.iter().filter(|m|m.kind=="interface").collect::<Vec<_>>()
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
        project.apply(next, &mut self.verilog.lock().unwrap());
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
        self.client
            .publish_diagnostics(uri, diagnostics, Some(version))
            .await;
    }
}

#[tower_lsp::async_trait]
impl LanguageServer for Backend {
    async fn initialize(&self, params: InitializeParams) -> Result<InitializeResult> {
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
        self.verilog.lock().unwrap().set_roots(roots);
        if self.mode == Mode::Unified {
            *self.project.lock().await = Project::new(&params);
            self.refresh(vec![]).await;
        }
        Ok(InitializeResult {
            capabilities: ServerCapabilities {
                experimental: (self.mode == Mode::Unified).then(capabilities),
                text_document_sync: Some(TextDocumentSyncCapability::Kind(
                    TextDocumentSyncKind::INCREMENTAL,
                )),
                workspace_symbol_provider: (self.mode == Mode::Unified)
                    .then_some(OneOf::Left(true)),
                document_symbol_provider: Some(OneOf::Left(true)),
                completion_provider: Some(CompletionOptions {
                    resolve_provider: Some(false),
                    trigger_characters: Some(vec![".".to_string(), "#".to_string()]),
                    ..Default::default()
                }),
                hover_provider: Some(HoverProviderCapability::Simple(true)),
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
            let watchers: Vec<_> = ["v", "vh", "vl", "sv", "svh", "f"]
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
        Ok(())
    }

    async fn did_open(&self, params: DidOpenTextDocumentParams) {
        let d = params.text_document;
        if self.mode == Mode::Unified && sv::supports(&d) {
            self.update(
                &self.verilog,
                d.uri,
                Document::parse(d.text, d.version),
                true,
            )
            .await;
        } else {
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
        if let Some(old) = self.snapshot(&d.uri) {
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
        self.workspace.lock().unwrap().remove(&uri);
        if self.mode == Mode::Unified {
            let modified = self
                .project
                .lock()
                .await
                .restore(&uri, &mut self.verilog.lock().unwrap());
            if modified {
                self.refresh(vec![uri.clone()]).await;
            }
        }
        self.client.publish_diagnostics(uri, vec![], None).await;
    }

    async fn did_change_watched_files(&self, params: DidChangeWatchedFilesParams) {
        if self.mode == Mode::Unified {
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
        Ok(self
            .snapshot(&params.text_document.uri)
            .map(|doc| DocumentSymbolResponse::Nested(doc.symbols.clone())))
    }

    async fn completion(&self, params: CompletionParams) -> Result<Option<CompletionResponse>> {
        let p = params.text_document_position;
        if self.snapshot(&p.text_document.uri).is_none() {
            return Ok(
                sv::completion(&self.verilog.lock().unwrap(), &p).map(CompletionResponse::Array)
            );
        }
        let mut items = Vec::new();
        for keyword in KEYWORDS {
            items.push(CompletionItem {
                label: (*keyword).to_string(),
                kind: Some(CompletionItemKind::KEYWORD),
                detail: Some("BSV keyword".to_string()),
                ..Default::default()
            });
        }
        for ty in TYPES {
            items.push(CompletionItem {
                label: (*ty).to_string(),
                kind: Some(CompletionItemKind::TYPE_PARAMETER),
                detail: Some("BSV built-in type".to_string()),
                ..Default::default()
            });
        }
        let names: Vec<_> = self
            .workspace
            .lock()
            .unwrap()
            .names
            .keys()
            .cloned()
            .collect();
        for label in names {
            items.push(CompletionItem {
                label,
                kind: Some(CompletionItemKind::MODULE),
                detail: Some("BSV declaration".into()),
                ..Default::default()
            });
        }
        Ok(Some(CompletionResponse::Array(items)))
    }

    async fn hover(&self, params: HoverParams) -> Result<Option<Hover>> {
        let p = params.text_document_position_params;
        let Some(snapshot) = self.snapshot(&p.text_document.uri) else {
            return Ok(sv::hover(&self.verilog.lock().unwrap(), &p));
        };
        let Some((node, word)) = snapshot.source().token(p.position) else {
            return Ok(None);
        };
        let doc = keyword_docs(word)
            .map(|s| s.to_string())
            .or_else(|| match node.kind() {
                "identifier" => Some(format!("BSV identifier: {}", word)),
                "type_identifier" | "type_name" => Some(format!("BSV type: {}", word)),
                _ => None,
            });
        let Some(doc) = doc else { return Ok(None) };
        Ok(Some(Hover {
            contents: HoverContents::Markup(MarkupContent {
                kind: MarkupKind::Markdown,
                value: doc,
            }),
            range: Some(snapshot.source().range(node)),
        }))
    }

    async fn goto_definition(
        &self,
        params: GotoDefinitionParams,
    ) -> Result<Option<GotoDefinitionResponse>> {
        let p = params.text_document_position_params;
        let uri = p.text_document.uri.clone();
        let Some(snapshot) = self.snapshot(&uri) else {
            return Ok(sv::definition(&self.verilog.lock().unwrap(), &p)
                .map(GotoDefinitionResponse::Scalar));
        };
        let Some((_, word)) = snapshot.source().token(p.position) else {
            return Ok(None);
        };
        Ok(self
            .workspace
            .lock()
            .unwrap()
            .definition(&uri, word)
            .map(GotoDefinitionResponse::Scalar))
    }

    async fn references(&self, params: ReferenceParams) -> Result<Option<Vec<Location>>> {
        Ok(sv::references(&self.verilog.lock().unwrap(), params))
    }
    async fn code_action(&self, params: CodeActionParams) -> Result<Option<CodeActionResponse>> {
        Ok(sv::connect_ports(&self.verilog.lock().unwrap(), params)
            .map(|action| vec![CodeActionOrCommand::CodeAction(action)]))
    }
    async fn prepare_call_hierarchy(
        &self,
        params: CallHierarchyPrepareParams,
    ) -> Result<Option<Vec<CallHierarchyItem>>> {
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
        Ok(Some(sv::incoming(
            &self.verilog.lock().unwrap(),
            params.item,
        )))
    }
    async fn outgoing_calls(
        &self,
        params: CallHierarchyOutgoingCallsParams,
    ) -> Result<Option<Vec<CallHierarchyOutgoingCall>>> {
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
        mode,
        project: Default::default(),
        verilog: Default::default(),
        client,
        workspace: Default::default(),
    })
    .custom_method("OneHDL/project", Backend::project_view)
    .custom_method("OneHDL/structure", Backend::structure)
    .finish();
    Server::new(stdin, stdout, socket).serve(service).await;
}
