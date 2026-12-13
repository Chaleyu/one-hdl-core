use crate::Tool;
use regex::Regex;
use serde::Serialize;
use std::sync::LazyLock;

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Error,
    Warning,
    Note,
}

/// Preserve native one-based positions. A missing column is not an inferred UTF-16 offset.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Diagnostic {
    pub source: Tool,
    pub path: String,
    pub line: u32,
    pub column: Option<u32>,
    pub end_column: Option<u32>,
    pub severity: Severity,
    pub code: Option<String>,
    pub message: String,
}

static LOCATION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^(?:%(Error|Warning|Info)(?:-([\w-]+))?:\s+)?(.+?):(\d+)(?::(\d+)(?:-(\d+))?)?:\s*(.+)$",
    )
    .unwrap()
});

fn parse(tool: Tool, line: &str) -> Option<Diagnostic> {
    let c = LOCATION.captures(line.trim())?;
    let mut path = &c[3];
    if tool == Tool::VeribleFormat {
        // The formatter can print the same file name before its own diagnostic.
        if let Some((a, b)) = path.split_once(": ") {
            if a == b {
                path = b;
            }
        }
    }
    let mut msg = &c[7];
    let mut code = c.get(2).map(|s| s.as_str().to_owned());
    let severity = if let Some(level) = c.get(1) {
        match level.as_str() {
            "Warning" => Severity::Warning,
            "Info" => Severity::Note,
            _ => Severity::Error,
        }
    } else if let Some(rest) = msg.strip_prefix("warning: ") {
        msg = rest;
        Severity::Warning
    } else if let Some(rest) = msg.strip_prefix("note: ") {
        msg = rest;
        Severity::Note
    } else if tool == Tool::VeribleLint && msg.ends_with(']') && !msg.starts_with("syntax error") {
        if let Some((detail, rule)) = msg[..msg.len() - 1].rsplit_once(" [") {
            msg = detail;
            code = Some(rule.to_owned());
        }
        Severity::Warning
    } else {
        msg = msg.strip_prefix("error: ").unwrap_or(msg);
        Severity::Error
    };
    let number = |i| c.get(i)?.as_str().parse::<u32>().ok().filter(|&n| n > 0);
    Some(Diagnostic {
        source: tool,
        path: path
            .strip_prefix("./")
            .or_else(|| path.strip_prefix(".\\"))
            .unwrap_or(path)
            .into(),
        line: number(4)?,
        column: number(5),
        end_column: number(6),
        severity,
        code,
        message: msg.into(),
    })
}

pub fn collect(tool: Tool, stdout: &str, stderr: &str) -> Vec<Diagnostic> {
    stdout
        .lines()
        .chain(stderr.lines())
        .filter_map(|s| parse(tool, s))
        .take(4096)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn positions_and_native_codes() {
        let d = parse(Tool::Slang, r"C:\工程 path\a.sv:5:7: error: unknown name").unwrap();
        assert_eq!(d.path, r"C:\工程 path\a.sv");
        assert_eq!((d.line, d.column), (5, Some(7)));
        assert_eq!(d.message, "unknown name");
        let d = parse(Tool::Iverilog, "./file.v:3: syntax error").unwrap();
        assert_eq!(d.column, None);
        let d = parse(
            Tool::Verilator,
            "%Warning-WIDTHEXPAND: rtl/x.sv:9:5: size mismatch",
        )
        .unwrap();
        assert_eq!(d.code.as_deref(), Some("WIDTHEXPAND"));
        assert_eq!(d.severity, Severity::Warning);
        let d = parse(
            Tool::VeribleLint,
            "./a.sv:1:8-10: Wrong name [Style: file-names] [module-filename]",
        )
        .unwrap();
        assert_eq!(d.end_column, Some(10));
        assert_eq!(d.code.as_deref(), Some("module-filename"));
        let d = parse(Tool::VeribleFormat, "./bad.sv: ./bad.sv:2:16: syntax error").unwrap();
        assert_eq!(d.path, "bad.sv");
        assert!(parse(Tool::Verilator, "%Error: Exiting due to 1 error(s)").is_none());
    }
}
