//! Bind one compiler invocation to the same immutable documents used by the graph.
use super::{disk_project, graph, tools, Backend, Mode, Project, Verilog, Workspace};
use hdl_core::Document;
pub(crate) mod packages;
use hdl_tools::{Family, ProjectInput, Report, Source, Tool};
use serde::{Deserialize, Serialize};
use std::{io, path::Path, sync::Arc};
use tower_lsp::{
    jsonrpc::{Error, Result},
    lsp_types::Url,
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Request {
    root_uri: Url,
    tool: Tool,
    xpr: Option<std::path::PathBuf>,
    revision: u64,
    input_digest: String,
    snapshot_digest: String,
}

#[derive(Serialize)]
pub struct ProjectReport {
    #[serde(flatten)]
    pub report: Report,
    project: Evidence,
    #[serde(rename = "editorDiagnostics")]
    pub editor_diagnostics: super::publish::Messages,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Evidence {
    root_uri: Url,
    #[serde(flatten)]
    input: ProjectInput,
    #[serde(flatten)]
    identity: graph::Identity,
    default_library: String,
}

struct Snapshot {
    evidence: Evidence,
    documents: Vec<(Url, Text)>,
}

enum Text {
    Sv(Arc<Document<Verilog>>),
    Vhdl(Arc<Document<super::Vhdl>>),
    Bsv(Arc<Document<super::Bsv>>),
    Disk(String),
}
impl Text {
    fn text(&self) -> &str {
        match self {
            Self::Sv(d) => d.source().text(),
            Self::Bsv(d) => d.source().text(),
            Self::Vhdl(d) => d.source().text(),
            Self::Disk(s) => s,
        }
    }
    fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Sv(a), Self::Sv(b)) => Arc::ptr_eq(a, b),
            (Self::Vhdl(a), Self::Vhdl(b)) => Arc::ptr_eq(a, b),
            (Self::Bsv(a), Self::Bsv(b)) => Arc::ptr_eq(a, b),
            (Self::Disk(a), Self::Disk(b)) => a == b,
            _ => false,
        }
    }
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

impl Snapshot {
    fn capture(root: &Path, project: &Project, index: &Workspace<Verilog>) -> io::Result<Self> {
        let input = project
            .inputs
            .get(root)
            .ok_or_else(|| invalid("No active project"))?;
        if let Some(issue) = input.issues.first() {
            return Err(invalid(&format!("Incomplete project input: {issue}")));
        }
        let root = project.editor_root(root);
        let mut documents = Vec::new();
        let mut remaining = hdl_tools::MAX_TOTAL;
        let mut libraries = std::collections::BTreeSet::new();
        let mut tops = vec![];
        for unit in &input.sources {
            let uri = Url::from_file_path(root.join(&unit.path))
                .map_err(|_| invalid("Invalid source URI"))?;
            let doc = index
                .docs
                .get(&uri)
                .ok_or_else(|| invalid("Missing indexed project source"))?;
            let len = doc.source().text().len();
            if len > remaining.min(hdl_tools::MAX_FILE) {
                return Err(invalid("Project snapshot exceeds tool limits"));
            }
            remaining -= len;
            documents.push((uri, Text::Sv(doc.clone())));
            if !unit.is_header() {
                libraries.insert(unit.library_name());
                if let Some(top) = &input.top {
                    for m in &doc.analysis.modules {
                        if m.kind == "module" && &m.name == top {
                            tops.push(unit.library_name());
                        }
                    }
                }
            }
        }
        let default_library = match libraries.len() {
            0 => return Err(invalid("No project compilation units")),
            1 => *libraries.first().unwrap(),
            _ if tops.len() == 1 => tops[0],
            _ => {
                return Err(invalid(
                    "Multiple libraries require a unique explicit top module",
                ))
            }
        }
        .to_owned();
        Ok(Self {
            evidence: Evidence {
                root_uri: Url::from_file_path(root).map_err(|_| invalid("Invalid project URI"))?,
                input: input.clone(),
                identity: graph::identity(root, input, index, &project.digests()),
                default_library,
            },
            documents,
        })
    }

    fn report_items(&self, report: &Report) -> super::publish::Messages {
        super::publish::convert(
            report,
            self.evidence
                .input
                .sources
                .iter()
                .zip(&self.documents)
                .map(|(unit, (uri, doc))| (unit.path.as_str(), uri, doc.text())),
        )
    }

    async fn execute(&self, tool: Tool) -> io::Result<Report> {
        let input = &self.evidence.input;
        let sources = input
            .sources
            .iter()
            .zip(&self.documents)
            .map(|(unit, (_, doc))| Source {
                path: unit.path.clone().into(),
                text: doc.text().to_owned(),
            })
            .collect();
        hdl_tools::run_project(tool, input, sources, &self.evidence.default_library).await
    }
}

pub async fn compile_project(root: &Path, tool: Tool) -> io::Result<ProjectReport> {
    let root = root.canonicalize()?;
    let snapshot = if tool.family() == Family::Verilog {
        let (project, index) = disk_project(&root)?;
        Snapshot::capture(&root, &project, &index)?
    } else {
        packages::read(&root, &root, &[], tool, None)?.capture(None)?
    };
    let report = snapshot.execute(tool).await?;
    Ok(ProjectReport {
        editor_diagnostics: snapshot.report_items(&report),
        report,
        project: snapshot.evidence,
    })
}

fn request_error(error: io::Error) -> Error {
    if error.kind() == io::ErrorKind::InvalidInput {
        Error::invalid_params(error.to_string())
    } else {
        Error::internal_error()
    }
}

impl Backend {
    pub(super) async fn project_tool(&self, q: Request) -> Result<ProjectReport> {
        self.run_checked(&q.root_uri, q.tool, Some(&q), None).await
    }

    pub(super) async fn run_checked(
        &self,
        root_uri: &Url,
        tool: Tool,
        expected: Option<&Request>,
        saved: Option<&Url>,
    ) -> Result<ProjectReport> {
        if self.mode != Mode::Unified {
            return Err(Error::method_not_found());
        }
        if !tools::enabled(tool) {
            return Err(Error::invalid_params("Tool not enabled by server host"));
        }
        let _slot = tools::SLOTS
            .acquire()
            .await
            .map_err(|_| Error::internal_error())?;
        let snapshot = self
            .compiler_snapshot(root_uri, tool, expected.and_then(|q| q.xpr.clone()))
            .await?;
        let evidence = &snapshot.evidence;
        if expected.is_some_and(|q| {
            q.revision != evidence.input.revision
                || q.input_digest != evidence.identity.input_digest
                || q.snapshot_digest != evidence.identity.snapshot_digest
        }) || saved
            .is_some_and(|uri| !snapshot.documents.iter().any(|(member, _)| member == uri))
        {
            return Err(Error::invalid_params("Stale project snapshot"));
        }
        let report = snapshot.execute(tool).await.map_err(request_error)?;
        let result = snapshot.report_items(&report);
        let now = self
            .compiler_snapshot(root_uri, tool, expected.and_then(|q| q.xpr.clone()))
            .await
            .map_err(|_| Error::invalid_params("Project changed during compilation"))?;
        if now.evidence.input != evidence.input
            || now.evidence.identity != evidence.identity
            || now
                .documents
                .iter()
                .zip(&snapshot.documents)
                .any(|((uri, a), (old, b))| uri != old || !a.same(b))
        {
            return Err(Error::invalid_params("Project changed during compilation"));
        }
        Ok(ProjectReport {
            editor_diagnostics: result,
            report,
            project: snapshot.evidence,
        })
    }
}
