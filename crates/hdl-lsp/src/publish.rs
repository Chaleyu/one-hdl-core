//! Convert the compiler report once for both hosts. Only indexed members can
//! receive diagnostics. Native line numbers start at one and LSP uses UTF-16.
use super::{tools, Backend, Mode};
use hdl_tools::{Family, Report, Severity, Status, Tool};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    time::Duration,
};
use tokio::task::JoinHandle;
use tower_lsp::lsp_types::*;

pub type Messages = BTreeMap<Url, Vec<Diagnostic>>;

pub fn convert<'a>(
    report: &Report,
    files: impl Iterator<Item = (&'a str, &'a Url, &'a str)>,
) -> Messages {
    let mut result = Messages::new();
    let files: BTreeMap<_, _> = files
        .map(|(path, uri, text)| (Path::new(path), (uri, text)))
        .collect();
    let mut lines = BTreeMap::new();
    let mut seen = BTreeSet::new();
    for d in &report.diagnostics {
        let path = Path::new(&d.path);
        let Some(&(uri, text)) = files.get(path) else {
            continue;
        };
        let row = d.line.saturating_sub(1);
        let rows = lines
            .entry(path)
            .or_insert_with(|| text.lines().collect::<Vec<_>>());
        let Some(&line) = rows.get(row as usize) else {
            continue;
        };
        // Verilator can print preprocessed columns. Avoid selecting the wrong
        // token in the original file. Icarus typically omits columns entirely.
        let byte = d
            .column
            .and_then(|n| n.checked_sub(1))
            .map(|v| v as usize)
            .filter(|&n| {
                (report.tool == Tool::Slang
                    || (report.tool.family() != Family::Verilog
                        && line.is_ascii()
                        && !line.contains('\t')))
                    && line.is_char_boundary(n)
            });
        let start = byte.unwrap_or_else(|| line.len() - line.trim_start().len());
        let end = if byte.is_some() {
            start + line[start..].chars().next().map_or(0, char::len_utf8)
        } else {
            line.len()
        };
        let pos = |i| Position::new(row, line[..i].encode_utf16().count() as u32);
        let severity = match d.severity {
            Severity::Error => DiagnosticSeverity::ERROR,
            Severity::Warning => DiagnosticSeverity::WARNING,
            Severity::Note => DiagnosticSeverity::INFORMATION,
        };
        if !seen.insert((
            uri,
            row,
            start,
            &d.code,
            &d.message,
            severity == DiagnosticSeverity::ERROR,
        )) {
            continue;
        }
        result.entry(uri.clone()).or_default().push(Diagnostic {
            range: Range::new(pos(start), pos(end)),
            severity: Some(severity),
            source: Some(format!("one-hdl/{}", report.tool.info().executable)),
            code: d.code.clone().map(NumberOrString::String),
            message: d.message.clone(),
            ..Default::default()
        });
    }
    result
}

#[derive(Default)]
pub struct State {
    tools: Vec<Tool>,
    syntax: BTreeMap<Url, (i32, Vec<Diagnostic>)>,
    roots: BTreeMap<(Url, Family), Run>,
    serial: u64,
}

#[derive(Default)]
struct Run {
    serial: u64,
    job: Option<JoinHandle<()>>,
    published: BTreeSet<Url>,
    pending: Option<Url>,
}

impl State {
    pub fn configure(&mut self, options: Option<&serde_json::Value>) -> bool {
        for name in options
            .and_then(|o| o.get("projectDiagnostics"))
            .and_then(|v| v.as_array())
            .into_iter()
            .flatten()
        {
            if let Ok(
                tool @ (Tool::Slang | Tool::Iverilog | Tool::Verilator | Tool::Ghdl | Tool::Bsc),
            ) = serde_json::from_value::<Tool>(name.clone())
            {
                if tools::enabled(tool) && !self.tools.contains(&tool) {
                    self.tools.push(tool);
                }
            }
        }
        !self.tools.is_empty()
    }

    pub fn stop(&mut self) {
        for run in self.roots.values_mut() {
            if let Some(job) = run.job.take() {
                job.abort();
            }
        }
        self.roots.clear();
    }
}

impl Backend {
    pub(super) fn sv_root(&self, uri: &Url) -> Option<Url> {
        self.verilog.lock().unwrap().owner(uri).cloned()
    }

    // Serialize publishing and clearing so a late job cannot replace a newer view.
    pub(super) async fn invalidate(&self, root: &Url, family: Family) {
        let mut state = self.publications.lock().await;
        if let Some(run) = state.roots.remove(&(root.clone(), family)) {
            if let Some(job) = run.job {
                job.abort();
            }
            for uri in run.published {
                let saved = state.syntax.get(&uri);
                self.client
                    .publish_diagnostics(
                        uri,
                        saved.map(|(_, d)| d.clone()).unwrap_or_default(),
                        saved.map(|(v, _)| *v),
                    )
                    .await;
            }
        }
    }

    pub(super) async fn syntax(&self, uri: &Url, value: Option<(i32, Vec<Diagnostic>)>) {
        if !self.on_save.get().copied().unwrap_or(false) {
            return;
        }
        let Some(family) = Family::source(Path::new(uri.path())) else {
            return;
        };
        if let Some(root) = self.sv_root(uri) {
            self.invalidate(&root, family).await;
        }
        let mut state = self.publications.lock().await;
        if let Some(item) = value {
            state.syntax.insert(uri.clone(), item);
        } else {
            state.syntax.remove(uri);
        }
    }

    pub(super) async fn watched(&self, root: &Url, uri: &Url) {
        let path = Path::new(uri.path());
        if path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("xpr"))
        {
            for family in [Family::Verilog, Family::Vhdl, Family::Bsv] {
                self.invalidate(root, family).await;
            }
            return;
        }
        let family = match path.file_name().and_then(|s| s.to_str()) {
            Some("vhdl.f") => Family::Vhdl,
            Some("bsv.f") => Family::Bsv,
            _ if path.extension().is_some_and(|e| e == "f") => Family::Verilog,
            _ => match Family::source(path) {
                Some(f) => f,
                None => return,
            },
        };
        let pending = self
            .publications
            .lock()
            .await
            .roots
            .get(&(root.clone(), family))
            .and_then(|r| r.pending.clone());
        if pending.as_ref() == Some(uri) {
            // An editor save is often followed by a file watcher event.
            self.saved(uri.clone()).await;
        } else {
            self.invalidate(root, family).await;
        }
    }

    pub(super) async fn saved(&self, uri: Url) {
        if self.mode != Mode::Unified || !self.on_save.get().copied().unwrap_or(false) {
            return;
        }
        let Some(root) = self.sv_root(&uri) else {
            return;
        };
        let Some(family) = Family::source(Path::new(uri.path())) else {
            return;
        };
        let tools: Vec<_> = {
            let state = self.publications.lock().await;
            if !state.syntax.contains_key(&uri) {
                return;
            }
            state
                .tools
                .iter()
                .copied()
                .filter(|t| t.family() == family)
                .collect()
        };
        if tools.is_empty() {
            return;
        }
        self.invalidate(&root, family).await;
        let mut state = self.publications.lock().await;
        state.serial += 1;
        let serial = state.serial;
        let server = self.clone();
        let key = (root.clone(), family);
        let pending = Some(uri.clone());
        let job = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(250)).await;
            if family == Family::Verilog {
                server.refresh(vec![uri.clone()]).await;
            }
            let mut messages = Messages::new();
            let mut jobs = tokio::task::JoinSet::new();
            for tool in tools {
                let server = server.clone();
                let root = key.0.clone();
                let saved = uri.clone();
                jobs.spawn(async move {
                    (
                        tool,
                        server.run_checked(&root, tool, None, Some(&saved)).await,
                    )
                });
            }
            while let Some(job) = jobs.join_next().await {
                let Ok((tool, result)) = job else {
                    continue;
                };
                let report = match result {
                    Ok(report) => report,
                    Err(err) => {
                        server
                            .client
                            .log_message(
                                MessageType::WARNING,
                                format!("{}: {err}", tool.info().executable),
                            )
                            .await;
                        continue;
                    }
                };
                if report.report.status != Status::Success && report.editor_diagnostics.is_empty() {
                    server
                        .client
                        .log_message(
                            MessageType::WARNING,
                            format!(
                                "{}: {:?} {}",
                                tool.info().executable,
                                report.report.status,
                                report.report.stderr.lines().next().unwrap_or("")
                            ),
                        )
                        .await;
                }
                for (uri, items) in report.editor_diagnostics {
                    messages.entry(uri).or_default().extend(items);
                }
            }
            let mut state = server.publications.lock().await;
            if !state.roots.get(&key).is_some_and(|r| r.serial == serial) {
                return;
            }
            state.roots.get_mut(&key).unwrap().pending = None;
            for (uri, mut items) in messages {
                let version = state.syntax.get(&uri).map(|(v, syntax)| {
                    items.extend_from_slice(syntax);
                    *v
                });
                state
                    .roots
                    .get_mut(&key)
                    .unwrap()
                    .published
                    .insert(uri.clone());
                server.client.publish_diagnostics(uri, items, version).await;
            }
        });
        state.roots.insert(
            (root, family),
            Run {
                serial,
                pending,
                job: Some(job),
                ..Default::default()
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_members_utf16_and_deduplication() {
        let uri = Url::parse("file:///test/top.sv").unwrap();
        let mut report = Report {
            schema: 1,
            tool: Tool::Slang,
            inputs: vec![],
            status: Status::Failed,
            exit_code: Some(1),
            diagnostics: vec![],
            stdout: String::new(),
            stderr: String::new(),
            formatted_text: None,
        };
        for path in ["top.sv", "top.sv", "../top.sv", "other/top.sv"] {
            report.diagnostics.push(hdl_tools::Diagnostic {
                source: Tool::Slang,
                path: path.into(),
                line: 2,
                column: Some(5),
                end_column: None,
                severity: Severity::Error,
                code: Some("test".into()),
                message: "bad".into(),
            });
        }
        let result = convert(
            &report,
            std::iter::once(("top.sv", &uri, "// hi\r\n🚀x\r\n")),
        );
        assert_eq!(result.len(), 1);
        assert_eq!(result[&uri].len(), 1);
        assert_eq!(
            result[&uri][0].range,
            Range::new(Position::new(1, 2), Position::new(1, 3))
        );
    }
}
