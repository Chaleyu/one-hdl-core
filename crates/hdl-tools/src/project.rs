//! The ordered, data-only project description consumed by the index, graph and compilers.
use super::{invalid, Source, Tool};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    io,
    path::{Component, Path, PathBuf},
};

#[derive(Default, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProjectInput {
    pub schema: u32,
    pub revision: u64,
    pub target: String,
    pub top: Option<String>,
    pub sources: Vec<Unit>,
    #[serde(default)]
    pub defines: Vec<String>,
    #[serde(default)]
    pub include_dirs: Vec<String>,
    #[serde(default)]
    pub issues: Vec<String>,
}

#[derive(Clone, Serialize, Deserialize, PartialEq)]
pub struct Unit {
    pub path: String,
    pub language: String,
    pub origin: String,
    #[serde(default)]
    pub library: String,
    #[serde(
        default,
        rename = "libraryFile",
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub library_file: bool,
}

impl Unit {
    pub fn is_header(&self) -> bool {
        self.path.ends_with(".svh") || self.path.ends_with(".vh")
    }

    pub fn library_name(&self) -> &str {
        if self.library.is_empty() {
            "work"
        } else {
            &self.library
        }
    }
}

#[derive(Default)]
pub(super) struct Invocation {
    pub args: Vec<PathBuf>,
    pub steps: Vec<Vec<PathBuf>>,
    pub include_dirs: Vec<PathBuf>,
    pub library_map: String,
    pub iverilog_list: String,
}

fn identifier(value: &str) -> bool {
    let mut bytes = value.bytes();
    bytes
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == b'_')
        && bytes.all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'$')
}

// Some drivers treat path arguments as glob patterns, comma lists or map syntax.
fn literal_path(value: &str) -> bool {
    !value
        .chars()
        .any(|c| c.is_control() || r#",*?[]"\;"#.contains(c))
        && Path::new(value)
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
}

impl ProjectInput {
    pub(super) fn invocation(
        &self,
        tool: Tool,
        sources: &[Source],
        default_lib: &str,
    ) -> io::Result<Invocation> {
        if self.schema != 1
            || !matches!(self.target.as_str(), "design" | "simulation")
            || !self.issues.is_empty()
            || sources.len() != self.sources.len()
        {
            return Err(invalid("Incomplete or unsupported project configuration"));
        }
        if matches!(tool, Tool::Ghdl | Tool::Bsc) {
            return self.package_steps(tool, sources);
        }
        if !matches!(tool, Tool::Slang | Tool::Iverilog | Tool::Verilator) {
            return Err(invalid("Project mode requires a compiler"));
        }
        let mut invocation = Invocation::default();
        let args = &mut invocation.args;
        match tool {
            Tool::Slang => args.push("--diag-column-unit=byte".into()),
            Tool::Iverilog => args.push("-grelative-include".into()),
            Tool::Verilator => args.push("--relative-includes".into()),
            _ => {}
        }
        for dir in &self.include_dirs {
            if !literal_path(dir) {
                return Err(invalid(
                    "Expected a literal project-relative include directory",
                ));
            }
            let path = Path::new(".").join(dir);
            args.push(format!("-I{}", path.display()).into());
            invocation.include_dirs.push(path);
        }
        for define in &self.defines {
            let name = define
                .split_once('=')
                .map_or(define.as_str(), |(name, _)| name);
            if !identifier(name) || define.chars().any(char::is_control) {
                return Err(invalid("Expected a macro NAME or NAME=value"));
            }
            args.push(format!("-D{define}").into());
        }
        if let Some(top) = &self.top {
            if !identifier(top) {
                return Err(invalid("Invalid top module name"));
            }
            args.push(
                match tool {
                    Tool::Slang => "--top",
                    Tool::Iverilog => "-s",
                    _ => "--top-module",
                }
                .into(),
            );
            args.push(top.into());
        }
        let mut libraries = vec![];
        let mut seen = HashSet::new();
        // Icarus stops parsing options at the first positional file on some
        // platforms. Emit a controlled list to keep interleaved -v entries in order.
        let list = tool == Tool::Iverilog && self.sources.iter().any(|s| s.library_file);
        let mut files: Vec<PathBuf> = vec![];
        for (unit, source) in self.sources.iter().zip(sources) {
            if source.path != Path::new(&unit.path)
                || !literal_path(&unit.path)
                || !matches!(unit.language.as_str(), "verilog" | "systemverilog")
                || !identifier(unit.library_name())
            {
                return Err(invalid(
                    "Invalid or mismatched project source, language or library",
                ));
            }
            if unit.is_header() {
                if unit.library_file {
                    return Err(invalid("A header cannot be a library file"));
                }
                continue;
            }
            let lib = unit.library_name();
            if seen.insert(lib) {
                libraries.push(lib);
            }
            if lib != default_lib {
                invocation
                    .library_map
                    .push_str(&format!("library {lib} \"{}\";\n", unit.path));
            }
            if list {
                if unit.path.contains(['$', '#']) || unit.path.contains("//") {
                    return Err(invalid("Unsupported Icarus list path"));
                }
                if unit.library_file {
                    invocation.iverilog_list.push_str("-l ");
                }
                invocation
                    .iverilog_list
                    .push_str(&format!("./{}\n", unit.path));
            } else {
                if unit.library_file {
                    files.push("-v".into());
                }
                files.push(Path::new(".").join(&unit.path));
            }
        }
        if list {
            files.extend(["-c".into(), "./one-hdl.f".into()]);
        }
        if files.is_empty() || !seen.contains(default_lib) {
            return Err(invalid("Missing compilation units or default library"));
        }
        if libraries.len() > 1 {
            if tool != Tool::Slang || self.top.is_none() {
                return Err(invalid(
                    "Multiple logical libraries require Slang and a unique explicit top",
                ));
            }
            args.extend([
                "--libmap".into(),
                "./one-hdl.lib".into(),
                "-L".into(),
                default_lib.into(),
            ]);
            for lib in libraries.iter().filter(|&&lib| lib != default_lib) {
                args.extend(["-L".into(), (*lib).into()]);
            }
        }
        if tool == Tool::Slang {
            args.extend(["--defaultLibName".into(), default_lib.into()]);
        }
        args.extend(files);
        Ok(invocation)
    }
}

impl ProjectInput {
    // Keep command lines data-only. GHDL shares the library catalog directory
    // across steps. BSC resolves imports in the ordered package search path.
    fn package_steps(&self, tool: Tool, sources: &[Source]) -> io::Result<Invocation> {
        if self.top.is_some()
            || !self.include_dirs.is_empty()
            || (tool == Tool::Ghdl && !self.defines.is_empty())
        {
            return Err(invalid("Unsupported package compiler options"));
        }
        let mut plan = Invocation {
            include_dirs: vec![".one-hdl".into()],
            ..Default::default()
        };
        let mut library = String::new();
        let mut search = Vec::new();
        let mut seen = HashSet::new();
        for (unit, source) in self.sources.iter().zip(sources) {
            if unit.library_file
                || !literal_path(&unit.path)
                || Path::new(&unit.path) != source.path
                || unit.path.contains([':', '%'])
                || source.path.starts_with(".one-hdl")
            {
                return Err(invalid("Invalid compiler source path or library file"));
            }
            let path = Path::new(".").join(&unit.path);
            if tool == Tool::Ghdl {
                let name = unit.library_name();
                if unit.language != "vhdl"
                    || !name.starts_with(|c: char| c.is_ascii_alphabetic())
                    || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                    || name.ends_with('_')
                    || name.contains("__")
                {
                    return Err(invalid("Invalid VHDL library or language"));
                }
                if !library.eq_ignore_ascii_case(name) {
                    library = name.to_ascii_lowercase();
                    plan.steps.push(vec![format!("--work={library}").into()]);
                }
                plan.steps.last_mut().unwrap().push(path);
            } else {
                if unit.language != "bsv" || unit.library_name() != "work" {
                    return Err(invalid("Invalid Bluespec language or library"));
                }
                let dir = path.parent().unwrap().to_string_lossy().replace('\\', "/");
                if seen.insert(dir.clone()) {
                    search.push(dir);
                }
                plan.steps.push(vec![path]);
            }
        }
        if tool == Tool::Bsc {
            search.push("%/Libraries".into());
            plan.args.extend(["-p".into(), search.join(":").into()]);
            for define in &self.defines {
                if !identifier(define.split('=').next().unwrap())
                    || define.chars().any(char::is_control)
                {
                    return Err(invalid("Invalid Bluespec macro"));
                }
                plan.args.extend(["-D".into(), define.into()]);
            }
        }
        Ok(plan)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> (ProjectInput, Vec<Source>) {
        let sources: Vec<_> = ["defs.svh", "rtl/pkg.sv", "cells.v", "chip.sv"]
            .into_iter()
            .map(|name| Source {
                path: name.into(),
                text: String::new(),
            })
            .collect();
        let input = ProjectInput {
            schema: 1,
            target: "design".into(),
            top: Some("chip".into()),
            sources: sources
                .iter()
                .map(|s| Unit {
                    path: s.path.to_str().unwrap().to_owned(),
                    language: "systemverilog".into(),
                    origin: "test".into(),
                    library: "work".into(),
                    library_file: s.path == Path::new("cells.v"),
                })
                .collect(),
            include_dirs: vec!["ip headers".into(), "rtl".into()],
            defines: vec!["ENABLE".into(), "WIDTH=8".into()],
            ..Default::default()
        };
        (input, sources)
    }

    #[test]
    fn project_flags_keep_options_separate_and_preserve_order() {
        let (input, sources) = sample();
        for (tool, top_flag) in [
            (Tool::Iverilog, "-s"),
            (Tool::Verilator, "--top-module"),
            (Tool::Slang, "--top"),
        ] {
            let plan = input.invocation(tool, &sources, "work").unwrap();
            let args = plan
                .args
                .iter()
                .map(|s| s.to_string_lossy().replace('\\', "/"))
                .collect::<Vec<_>>();
            assert!(args.windows(6).any(|a| a
                == [
                    "-I./ip headers",
                    "-I./rtl",
                    "-DENABLE",
                    "-DWIDTH=8",
                    top_flag,
                    "chip"
                ]));
            if tool == Tool::Iverilog {
                assert_eq!(
                    plan.iverilog_list,
                    "./rtl/pkg.sv\n-l ./cells.v\n./chip.sv\n"
                );
            } else {
                assert_eq!(
                    &args[args.len() - 4..],
                    &["./rtl/pkg.sv", "-v", "./cells.v", "./chip.sv"]
                );
            }
            assert!(!args.iter().any(|arg| arg.ends_with(".svh")));
        }
    }

    #[test]
    fn rejects_inconsistent_or_unsafe_configuration() {
        let (mut input, mut sources) = sample();
        sources.swap(1, 2);
        assert!(input.invocation(Tool::Slang, &sources, "work").is_err());
        sources.swap(1, 2);
        input.sources[2].library = "other; library x".into();
        assert!(input.invocation(Tool::Slang, &sources, "work").is_err());
        input.sources[2].library = "other".into();
        assert!(input.invocation(Tool::Verilator, &sources, "work").is_err());
        let plan = input.invocation(Tool::Slang, &sources, "work").unwrap();
        assert_eq!(plan.library_map, "library other \"cells.v\";\n");
        input.include_dirs.push("../outside".into());
        assert!(input.invocation(Tool::Slang, &sources, "work").is_err());
    }
}
