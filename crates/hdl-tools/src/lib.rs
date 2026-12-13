//! Explicit, snapshot-based HDL checks. No shell, project-file expansion or source writes.
mod diagnostics;
pub mod evidence;
mod project;
pub use hdl_project::{Family, ProjectInput, Unit};
use project::{Invocation, Plan};
mod runner;
pub use diagnostics::{Diagnostic, Severity};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    env, fs,
    io::{self, Error, Read},
    path::{Component, Path, PathBuf},
    time::Duration,
};

pub use hdl_project::{MAX_FILE, MAX_FILES, MAX_TOTAL};
pub const TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Tool {
    Ghdl,
    Bsc,
    Slang,
    Iverilog,
    Verilator,
    VeribleSyntax,
    VeribleLint,
    VeribleFormat,
}

pub const TOOLS: [Tool; 8] = [
    Tool::Ghdl,
    Tool::Bsc,
    Tool::Slang,
    Tool::Iverilog,
    Tool::Verilator,
    Tool::VeribleSyntax,
    Tool::VeribleLint,
    Tool::VeribleFormat,
];

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Info {
    pub tool: Tool,
    pub executable: &'static str,
    pub environment: &'static str,
    pub path: Option<PathBuf>,
}

impl Tool {
    pub fn family(self) -> Family {
        match self {
            Self::Ghdl => Family::Vhdl,
            Self::Bsc => Family::Bsv,
            _ => Family::Verilog,
        }
    }

    pub fn info(self) -> Info {
        let (executable, environment) = match self {
            Self::Ghdl => ("ghdl", "ONE_HDL_GHDL"),
            Self::Bsc => ("bsc", "ONE_HDL_BSC"),
            Self::Slang => ("slang", "ONE_HDL_SLANG"),
            Self::Iverilog => ("iverilog", "ONE_HDL_IVERILOG"),
            Self::Verilator => ("verilator", "ONE_HDL_VERILATOR"),
            Self::VeribleSyntax => ("verible-verilog-syntax", "ONE_HDL_VERIBLE_SYNTAX"),
            Self::VeribleLint => ("verible-verilog-lint", "ONE_HDL_VERIBLE_LINT"),
            Self::VeribleFormat => ("verible-verilog-format", "ONE_HDL_VERIBLE_FORMAT"),
        };
        let path = match env::var_os(environment) {
            Some(value) => Some(PathBuf::from(value)).filter(|p| is_executable(p)),
            None => env::var_os("PATH").and_then(|paths| {
                let name = format!("{executable}{}", env::consts::EXE_SUFFIX);
                env::split_paths(&paths)
                    .map(|dir| dir.join(&name))
                    .find(|p| is_executable(p))
            }),
        };
        Info {
            tool: self,
            executable,
            environment,
            path,
        }
    }

    fn flags(self) -> &'static [&'static str] {
        match self {
            Self::Ghdl => &["-a", "--std=08", "--workdir=./.one-hdl", "-P./.one-hdl"],
            Self::Bsc => &[
                "-u",
                "-sim",
                "-bdir",
                "./.one-hdl",
                "-simdir",
                "./.one-hdl",
                "-info-dir",
                "./.one-hdl",
            ],
            Self::Slang => &["--color-diagnostics=false"],
            Self::Iverilog => &["-g2012", "-tnull"],
            Self::Verilator => &["--lint-only"],
            Self::VeribleSyntax | Self::VeribleLint => &[],
            Self::VeribleFormat => &["--failsafe_success=false"],
        }
    }
}

fn is_executable(path: &Path) -> bool {
    if !path.is_absolute() || path.to_str().is_none() || !path.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        path.metadata()
            .is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(windows)]
    {
        path.extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("exe"))
    }
    #[cfg(not(any(unix, windows)))]
    {
        true
    }
}

pub struct Source {
    pub path: PathBuf,
    pub text: String,
}

#[derive(Debug, Serialize)]
pub struct Input {
    pub path: PathBuf,
    pub sha256: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub schema: u32,
    pub tool: Tool,
    pub inputs: Vec<Input>,
    pub status: Status,
    pub exit_code: Option<i32>,
    pub diagnostics: Vec<Diagnostic>,
    pub stdout: String,
    pub stderr: String,
    pub formatted_text: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    Success,
    Failed,
    Timeout,
    OutputLimit,
    Unavailable,
    LaunchError,
}

fn invalid(reason: &str) -> Error {
    Error::new(io::ErrorKind::InvalidInput, reason)
}

fn validate_path(path: &Path) -> io::Result<()> {
    if !path.components().all(|p| matches!(p, Component::Normal(_)))
        || path.to_str().is_none_or(|s| s.contains(['\n', '\r', '\0']))
        || Family::source(path).is_none()
    {
        return Err(invalid("Expected a relative HDL source path"));
    }
    Ok(())
}

/// CLI inputs must be regular UTF-8 sources under the working directory.
pub fn read_files(root: &Path, paths: &[PathBuf]) -> io::Result<Vec<Source>> {
    let root = root.canonicalize()?;
    if paths.len() > MAX_FILES {
        return Err(invalid("Too many source files"));
    }
    let mut sources = Vec::new();
    let mut remaining = MAX_TOTAL;
    for arg in paths {
        let file = root.join(arg).canonicalize()?;
        let path = file
            .strip_prefix(&root)
            .map_err(|_| invalid("Source outside root"))?
            .to_path_buf();
        validate_path(&path)?;
        if !file.is_file() {
            return Err(invalid("Expected a regular file"));
        }
        let mut text = String::new();
        let limit = MAX_FILE.min(remaining);
        fs::File::open(file)?
            .take(limit as u64 + 1)
            .read_to_string(&mut text)?;
        if text.len() > limit {
            return Err(invalid("Source size limit exceeded"));
        }
        remaining -= text.len();
        sources.push(Source { path, text });
    }
    Ok(sources)
}

pub fn validate(tool: Tool, sources: &[Source]) -> io::Result<()> {
    if sources.is_empty() || sources.len() > MAX_FILES {
        return Err(invalid("Expected 1 to 4096 sources"));
    }
    if tool == Tool::VeribleFormat && sources.len() != 1 {
        return Err(invalid("Formatting requires exactly one source"));
    }
    let mut remaining = MAX_TOTAL;
    let mut seen = HashSet::new();
    for s in sources {
        validate_path(&s.path)?;
        if Family::source(&s.path) != Some(tool.family()) {
            return Err(invalid("Source language does not match tool"));
        }
        if !seen.insert(&s.path) {
            return Err(invalid("Duplicate source path"));
        }
        if s.text.len() > MAX_FILE.min(remaining) {
            return Err(invalid("Source size limit exceeded"));
        }
        remaining -= s.text.len();
    }
    Ok(())
}

fn initial_report(tool: Tool, sources: &[Source]) -> Report {
    Report {
        schema: 1,
        tool,
        inputs: sources
            .iter()
            .map(|s| Input {
                path: s.path.clone(),
                sha256: format!("{:x}", Sha256::digest(s.text.as_bytes())),
            })
            .collect(),
        status: Status::Unavailable,
        exit_code: None,
        diagnostics: vec![],
        stdout: String::new(),
        stderr: String::new(),
        formatted_text: None,
    }
}

/// Execute only the chosen tool. Every input is materialized in a private
/// directory, in the supplied order. Native tools still require trusted inputs.
pub async fn run(tool: Tool, sources: Vec<Source>) -> io::Result<Report> {
    validate(tool, &sources)?;
    if tool.family() != Family::Verilog {
        let mut input = ProjectInput {
            schema: 1,
            target: "design".into(),
            ..Default::default()
        };
        for source in &sources {
            input.sources.push(Unit {
                path: source
                    .path
                    .to_str()
                    .unwrap()
                    .replace(std::path::MAIN_SEPARATOR, "/"),
                language: if tool == Tool::Bsc { "bsv" } else { "vhdl" }.into(),
                origin: "explicit".into(),
                library: String::new(),
                library_file: false,
            });
        }
        return run_project(tool, &input, sources, "work").await;
    }
    let args = sources
        .iter()
        .map(|s| Path::new(".").join(&s.path))
        .collect();
    run_inputs(
        tool,
        sources,
        Invocation {
            args,
            ..Default::default()
        },
        None,
    )
    .await
}

/// Compile the exact ordered snapshots selected by the active project.
pub async fn run_project(
    tool: Tool,
    input: &ProjectInput,
    sources: Vec<Source>,
    default_library: &str,
) -> io::Result<Report> {
    validate(tool, &sources)?;
    let invocation = input.invocation(tool, &sources, default_library)?;
    run_inputs(tool, sources, invocation, None).await
}

async fn run_inputs(
    tool: Tool,
    sources: Vec<Source>,
    invocation: Invocation,
    mut capture: Option<&mut evidence::Capture>,
) -> io::Result<Report> {
    let mut report = initial_report(tool, &sources);
    let info = tool.info();
    let Some(program) = info.path else {
        report.stderr = format!(
            "Cannot find {}. Set {} to an absolute executable path.",
            info.executable, info.environment
        );
        return Ok(report);
    };
    let directory = tokio::task::spawn_blocking(move || -> io::Result<_> {
        let mut builder = tempfile::Builder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            builder.permissions(fs::Permissions::from_mode(0o700));
        }
        let directory = builder.prefix("one-hdl-").tempdir()?;
        for dir in invocation.include_dirs {
            fs::create_dir_all(directory.path().join(dir))?;
        }
        if !invocation.iverilog_list.is_empty() {
            fs::write(directory.path().join("one-hdl.f"), invocation.iverilog_list)?;
        }
        if !invocation.library_map.is_empty() {
            fs::write(directory.path().join("one-hdl.lib"), invocation.library_map)?;
        }
        for s in sources {
            let out = directory.path().join(&s.path);
            fs::create_dir_all(out.parent().unwrap())?;
            // create_new also rejects case aliases on case-insensitive volumes.
            use io::Write;
            fs::File::create_new(out)?.write_all(s.text.as_bytes())?;
        }
        Ok(directory)
    })
    .await??;
    let start = std::time::Instant::now();
    if let Some(out) = capture.as_mut() {
        let flag = if tool == Tool::Bsc { "-v" } else { "--version" };
        let mut version = initial_report(tool, &[]);
        runner::execute(
            &mut version,
            &program,
            directory.path(),
            &[flag.into()],
            TIMEOUT,
        )
        .await?;
        if version.status == Status::Success {
            out.version = version
                .stdout
                .lines()
                .chain(version.stderr.lines())
                .find(|s| !s.trim().is_empty())
                .map(|s| s.chars().take(256).collect());
        } else {
            report.status = version.status;
            report.stderr = version.stderr;
            report.exit_code = version.exit_code;
            return Ok(report);
        }
    }
    let mut args: Vec<PathBuf> = tool.flags().iter().map(PathBuf::from).collect();
    args.extend(invocation.args);
    let common = args.len();
    let mut steps = invocation.steps;
    if steps.is_empty() {
        steps.push(vec![]);
    }
    for step in steps {
        let Some(limit) = TIMEOUT.checked_sub(start.elapsed()) else {
            report.status = Status::Timeout;
            report.exit_code = None;
            break;
        };
        args.truncate(common);
        args.extend(step);
        runner::execute(&mut report, &program, directory.path(), &args, limit).await?;
        if report.status != Status::Success {
            break;
        }
    }
    report.diagnostics = diagnostics::collect(tool, &report.stdout, &report.stderr);
    if let Some(out) = capture.filter(|_| report.status == Status::Success) {
        if let Err(e) = out.read(&report, &program, directory.path(), start).await {
            out.error = Some(e.to_string());
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(path: &str) -> Source {
        Source {
            path: path.into(),
            text: String::new(),
        }
    }

    #[test]
    fn ordered_inputs_and_limits() {
        let inputs = [source("lib/defs.svh"), source("-顶 层.sv")];
        assert!(validate(Tool::Slang, &inputs).is_ok());
        assert!(validate(Tool::VeribleFormat, &inputs).is_err());
        assert!(validate(Tool::Slang, &[]).is_err());
        assert!(validate(Tool::Slang, &[source("a.v"), source("a.v")]).is_err());
        for path in ["/a.v", "rtl/../../x.sv", "file.f", "a\nb.v", "./x.v"] {
            assert!(validate(Tool::Slang, &[source(path)]).is_err(), "{path}");
        }
        let mut files: Vec<_> = (0..=MAX_TOTAL / MAX_FILE)
            .map(|i| Source {
                path: format!("{i}.sv").into(),
                text: "x".repeat(MAX_FILE),
            })
            .collect();
        assert!(validate(Tool::Slang, &files).is_err());
        files.truncate(1);
        files[0].text.push('x');
        assert!(validate(Tool::Slang, &files).is_err());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn terminates_slow_and_noisy_processes() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("fixture");
        for (body, limit, expected) in [
            (
                "sleep 30 & wait",
                Duration::from_millis(150),
                Status::Timeout,
            ),
            (
                "dd if=/dev/zero bs=1048576 count=5 2>/dev/null",
                Duration::from_secs(5),
                Status::OutputLimit,
            ),
        ] {
            fs::write(&script, format!("#!/bin/sh\n{body}\n")).unwrap();
            fs::set_permissions(&script, fs::Permissions::from_mode(0o700)).unwrap();
            let mut report = initial_report(Tool::VeribleSyntax, &[]);
            tokio::time::timeout(
                Duration::from_secs(8),
                runner::execute(&mut report, &script, dir.path(), &[], limit),
            )
            .await
            .unwrap()
            .unwrap();
            assert_eq!(report.status, expected);
            assert!(report.stdout.is_empty());
        }
    }
}
