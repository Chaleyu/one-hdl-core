//! Only the launching host can enable tools. Requests select indexed snapshots,
//! never an executable, command line, working directory or script.
use super::{Backend, Mode};
use hdl_tools::{Source, Tool, TOOLS};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;
use tokio::sync::Semaphore;
use tower_lsp::{
    jsonrpc::{Error, Result},
    lsp_types::VersionedTextDocumentIdentifier,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Request {
    tool: Tool,
    documents: Vec<VersionedTextDocumentIdentifier>,
}

pub(super) static SLOTS: Semaphore = Semaphore::const_new(2);

pub(super) fn enabled(tool: Tool) -> bool {
    std::env::var("ONE_HDL_LSP_TOOLS").is_ok_and(|s| {
        s.split(',').any(|id| {
            serde_json::from_value::<Tool>(Value::String(id.trim().into())).ok() == Some(tool)
        })
    })
}

impl Backend {
    pub(super) async fn list_tools(&self) -> Result<Value> {
        if self.mode != Mode::Unified {
            return Err(Error::method_not_found());
        }
        let tools = TOOLS
            .into_iter()
            .filter(|&t| enabled(t))
            .map(|tool| json!({"tool":tool,"available":tool.info().path.is_some()}))
            .collect::<Vec<_>>();
        Ok(json!({"schema":1,"tools":tools}))
    }

    pub(super) async fn run_tool(&self, q: Request) -> Result<Value> {
        if self.mode != Mode::Unified {
            return Err(Error::method_not_found());
        }
        if !enabled(q.tool) {
            return Err(Error::invalid_params("Tool not enabled by server host"));
        }
        if q.documents.is_empty() || q.documents.len() > hdl_tools::MAX_FILES {
            return Err(Error::invalid_params(
                "Expected 1 to 4096 indexed documents",
            ));
        }
        let _slot = SLOTS.acquire().await.map_err(|_| Error::internal_error())?;
        match q.tool.family() {
            hdl_tools::Family::Vhdl => Self::run_documents(q, &self.vhdl).await,
            hdl_tools::Family::Bsv => Self::run_documents(q, &self.workspace).await,
            hdl_tools::Family::Verilog => Self::run_documents(q, &self.verilog).await,
        }
    }

    async fn run_documents<A: hdl_core::Analysis + Send + Sync>(
        q: Request,
        store: &std::sync::Mutex<hdl_core::Workspace<A>>,
    ) -> Result<Value> {
        let snapshots = {
            let workspace = store.lock().unwrap();
            let root = workspace
                .owner(&q.documents[0].uri)
                .ok_or_else(|| Error::invalid_params("No workspace root"))?;
            let dir = root
                .to_file_path()
                .map_err(|_| Error::invalid_params("Expected a file workspace"))?;
            let mut snapshots = Vec::new();
            for item in &q.documents {
                if workspace.owner(&item.uri) != Some(root) {
                    return Err(Error::invalid_params(
                        "Tool inputs must share a workspace root",
                    ));
                }
                let path = item
                    .uri
                    .to_file_path()
                    .ok()
                    .and_then(|p| p.strip_prefix(&dir).ok().map(|p| p.to_owned()))
                    .ok_or_else(|| Error::invalid_params("Source outside workspace"))?;
                let doc = workspace
                    .docs
                    .get(&item.uri)
                    .filter(|d| d.version() == item.version)
                    .ok_or_else(|| Error::invalid_params("Unknown or stale HDL document"))?;
                snapshots.push((path, doc.clone()));
            }
            snapshots
        };
        let mut remaining = hdl_tools::MAX_TOTAL;
        let mut sources = Vec::with_capacity(snapshots.len());
        for (path, doc) in &snapshots {
            let text = doc.source().text();
            if text.len() > remaining.min(hdl_tools::MAX_FILE) {
                return Err(Error::invalid_params("Tool input limit exceeded"));
            }
            remaining -= text.len();
            sources.push(Source {
                path: path.clone(),
                text: text.to_owned(),
            });
        }
        let result = hdl_tools::run(q.tool, sources).await.map_err(|e| {
            if e.kind() == std::io::ErrorKind::InvalidInput {
                Error::invalid_params(e.to_string())
            } else {
                Error::internal_error()
            }
        })?;
        {
            let workspace = store.lock().unwrap();
            for (item, (_, old)) in q.documents.iter().zip(&snapshots) {
                if !workspace
                    .docs
                    .get(&item.uri)
                    .is_some_and(|d| Arc::ptr_eq(d, old))
                {
                    return Err(Error::invalid_params(
                        "Document changed during tool execution",
                    ));
                }
            }
        }
        let mut response = serde_json::to_value(result).map_err(|_| Error::internal_error())?;
        response["documents"] = json!(q.documents);
        Ok(response)
    }
}
