//! Collect only artifacts from this invocation, before dropping its private directory.
use super::*;
use std::{collections::BTreeSet, time::Instant};

pub mod packages;
pub mod slang;

#[derive(Default)]
pub struct Capture {
    pub version: Option<String>,
    pub error: Option<String>,
    pub dependencies: BTreeSet<String>,
    pub units: Vec<UnitName>,
    pub slang: Option<slang::Facts>,
    vhdl_files: std::collections::BTreeMap<String, Vec<String>>,
    pub entities: Vec<packages::Entity>,
    pub schedules: Vec<packages::Schedule>,
    pub detail_error: Option<String>,
}

pub struct UnitName {
    pub library: String,
    pub kind: String,
    pub name: String,
    pub owner: Option<String>,
}

pub async fn run(
    tool: Tool,
    input: &ProjectInput,
    sources: Vec<Source>,
    default_library: &str,
    single_unit: bool,
) -> io::Result<(Report, Capture)> {
    validate(tool, &sources)?;
    if sources.iter().any(|s| s.path.starts_with(".one-hdl")) {
        return Err(invalid("Reserved compiler output directory"));
    }
    let mut plan = input.invocation(tool, &sources, default_library)?;
    let mut capture = Capture::default();
    match tool {
        Tool::Slang => {
            plan.include_dirs.push(".one-hdl".into());
            let mut args = vec![
                "--ast-json",
                "./.one-hdl/ast.json",
                "--ast-json-source-info",
                "--ast-json-detailed-types",
                "--disable-instance-caching",
                "--all-deps",
                "./.one-hdl/deps.txt",
            ];
            if single_unit {
                args.push("--single-unit");
            }
            plan.args.splice(..0, args.into_iter().map(PathBuf::from));
        }
        Tool::Ghdl => {
            for source in &input.sources {
                capture
                    .vhdl_files
                    .entry(source.library_name().to_ascii_lowercase())
                    .or_default()
                    .push(source.path.clone());
            }
        }
        Tool::Bsc => plan.args.push("-show-schedule".into()),
        _ => return Err(invalid("Expected slang, ghdl or bsc")),
    }
    let mut report = run_inputs(tool, sources, plan, Some(&mut capture)).await?;
    if report.status == Status::Success
        && tool == Tool::Slang
        && capture.error.is_none()
        && input
            .sources
            .iter()
            .any(|u| !u.is_header() && !u.library_file && !capture.dependencies.contains(&u.path))
    {
        capture.error = Some("Slang dependency manifest omitted a compilation unit".into());
        capture.slang = None;
    }
    let mut seen = HashSet::new();
    report
        .diagnostics
        .retain(|d| seen.insert(serde_json::to_vec(d).unwrap()));
    Ok((report, capture))
}

fn artifact(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    let metadata = path.symlink_metadata()?;
    if !metadata.is_file() || metadata.len() > limit {
        return Err(invalid("Invalid or oversized compiler artifact"));
    }
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(limit + 1)
        .read_to_end(&mut bytes)?;
    if bytes.is_empty() || bytes.len() as u64 > limit {
        return Err(invalid("Empty or oversized compiler artifact"));
    }
    Ok(bytes)
}

impl Capture {
    pub(super) async fn read(
        &mut self,
        report: &Report,
        program: &Path,
        dir: &Path,
        start: Instant,
    ) -> io::Result<()> {
        let out = dir.join(".one-hdl");
        if !out.symlink_metadata()?.is_dir() {
            return Err(invalid("Invalid output directory"));
        }
        match report.tool {
            Tool::Slang => {
                // Treat paths from the compiler as keys only. Never open files named in its output.
                let known: HashSet<_> = report.inputs.iter().map(|i| i.path.as_path()).collect();
                let manifest = artifact(&out.join("deps.txt"), 1 << 20)?;
                for line in std::str::from_utf8(&manifest)
                    .map_err(|_| invalid("Non UTF-8 dependencies"))?
                    .lines()
                {
                    let p = Path::new(line);
                    let p = p.strip_prefix(".").unwrap_or(p);
                    if !known.contains(p) && p != Path::new("one-hdl.lib") {
                        return Err(invalid("Slang dependency outside staged inputs"));
                    }
                    if known.contains(p) {
                        self.dependencies
                            .insert(p.to_string_lossy().replace('\\', "/"));
                    }
                }
                if self.dependencies.is_empty() {
                    return Err(invalid("No staged dependencies"));
                }
                self.slang = Some(
                    tokio::task::spawn_blocking(move || {
                        slang::parse(&artifact(&out.join("ast.json"), 16 << 20)?)
                    })
                    .await??,
                );
            }
            Tool::Ghdl => {
                let mut listing = initial_report(Tool::Ghdl, &[]);
                for lib in self.vhdl_files.keys() {
                    let args = [
                        "--dir",
                        "--std=08",
                        "--workdir=./.one-hdl",
                        "-P./.one-hdl",
                        &format!("--work={lib}"),
                        lib,
                    ]
                    .map(PathBuf::from);
                    let limit = TIMEOUT
                        .checked_sub(start.elapsed())
                        .ok_or_else(|| invalid("GHDL catalog timeout"))?;
                    let from = listing.stdout.len();
                    runner::execute(&mut listing, program, dir, &args, limit).await?;
                    if listing.status != Status::Success || listing.stderr.contains("error:") {
                        return Err(invalid("GHDL catalog unavailable"));
                    }
                    for line in listing.stdout[from..].lines() {
                        let words = line.split_whitespace().collect::<Vec<_>>();
                        let (kind, name, owner) = match words.as_slice() {
                            [kind @ ("package" | "entity"), name] => (*kind, *name, None),
                            ["architecture", name, "of", owner] => {
                                ("architecture", *name, Some(owner.to_string()))
                            }
                            _ => continue,
                        };
                        self.units.push(UnitName {
                            library: lib.clone(),
                            kind: kind.into(),
                            name: name.into(),
                            owner,
                        });
                    }
                }
                if self.units.iter().any(|u| u.kind == "entity") {
                    if let Err(e) = self.interfaces(program, dir, start).await {
                        self.detail_error = Some(e.to_string());
                    }
                }
            }
            Tool::Bsc => {
                for entry in fs::read_dir(&out)? {
                    let entry = entry?;
                    let path = entry.path();
                    if path.extension().is_some_and(|e| e == "bo")
                        && entry.file_type()?.is_file()
                        && entry.metadata()?.len() > 0
                    {
                        self.units.push(UnitName {
                            library: "work".into(),
                            kind: "package".into(),
                            name: path.file_stem().unwrap().to_string_lossy().into_owned(),
                            owner: None,
                        });
                    }
                }
                self.units.sort_by(|a, b| a.name.cmp(&b.name));
                if let Err(e) = self.schedules(&out) {
                    self.detail_error = Some(e.to_string());
                }
            }
            _ => unreachable!(),
        }
        Ok(())
    }
}
