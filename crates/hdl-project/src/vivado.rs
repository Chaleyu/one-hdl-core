//! Static XPR import. No DTD, command evaluation, Tcl sourcing or IP expansion.
use crate::{Family, ProjectInput, Unit, MAX_FILE, MAX_FILES};
use roxmltree::{Document, Node, ParsingOptions};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Read},
    path::{Component, Path, PathBuf},
};

fn invalid(s: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, s.into())
}

pub fn discover(root: &Path) -> io::Result<Option<PathBuf>> {
    let mut found = None;
    for item in fs::read_dir(root)? {
        let path = item?.path();
        if path
            .extension()
            .is_some_and(|x| x.eq_ignore_ascii_case("xpr"))
            && !path.is_dir()
        {
            if found.is_some() {
                return Err(invalid(
                    "Multiple Vivado projects. Select an XPR explicitly",
                ));
            }
            found = Some(path);
        }
    }
    Ok(found)
}

fn checked(root: &Path, roots: &[PathBuf], path: &Path) -> io::Result<PathBuf> {
    let mut result = root.to_owned();
    for c in path
        .strip_prefix(root)
        .map_err(|_| invalid("Outside workspace"))?
        .components()
    {
        match c {
            Component::Normal(n) => result.push(n),
            Component::CurDir => (),
            Component::ParentDir if result != root => {
                result.pop();
            }
            _ => return Err(invalid("Path escapes workspace")),
        }
    }
    if roots
        .iter()
        .any(|r| r != root && r.starts_with(root) && result.starts_with(r))
        || result.canonicalize()? != result
    {
        return Err(invalid("Nested workspace or symlink"));
    }
    Ok(result)
}

fn attr<'a>(n: Node<'a, '_>, name: &str) -> Option<&'a str> {
    n.descendants()
        .find(|x| {
            (x.has_tag_name("Attr") || x.has_tag_name("Option"))
                && x.attribute("Name") == Some(name)
        })
        .and_then(|x| x.attribute("Val"))
}

pub fn read(root: &Path, roots: &[PathBuf], path: &Path, target: &str) -> io::Result<ProjectInput> {
    if !matches!(target, "design" | "simulation") {
        return Err(invalid("Unsupported project target"));
    }
    let file = checked(root, roots, &root.join(path))?;
    if !file.is_file()
        || !file
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("xpr"))
    {
        return Err(invalid("Expected .xpr file"));
    }
    let mut xml = String::new();
    fs::File::open(&file)?
        .take(MAX_FILE as u64 + 1)
        .read_to_string(&mut xml)?;
    if xml.len() > MAX_FILE {
        return Err(invalid("Oversized Vivado project"));
    }
    let doc = Document::parse_with_options(
        &xml,
        ParsingOptions {
            nodes_limit: 100_000,
            allow_dtd: false,
        },
    )
    .map_err(|e| invalid(format!("Invalid XPR: {e}")))?;
    if !doc.root_element().has_tag_name("Project") {
        return Err(invalid("Expected Vivado Project element"));
    }
    let dir = file.parent().unwrap();
    let stem = file.file_stem().unwrap().to_string_lossy();
    let resolve = |raw: &str, directory: bool| -> io::Result<String> {
        let raw = raw.replace('\\', "/");
        let (first, rest) = raw.split_once('/').unwrap_or((&raw, ""));
        let path = match first {
            "$PPRDIR" | "${PPRDIR}" => dir.join(rest),
            "$PSRCDIR" | "${PSRCDIR}" => dir.join(format!("{stem}.srcs")).join(rest),
            "$PGENDIR" | "${PGENDIR}" => dir.join(format!("{stem}.gen")).join(rest),
            _ => dir.join(&raw),
        };
        if raw.contains(['[', ']', '\0'])
            || rest.contains('$')
            || first.contains('$')
                && !matches!(
                    first,
                    "$PPRDIR" | "${PPRDIR}" | "$PSRCDIR" | "${PSRCDIR}" | "$PGENDIR" | "${PGENDIR}"
                )
        {
            return Err(invalid("Unsupported XPR expression"));
        }
        let full = checked(root, roots, &path)?;
        if (directory && !full.is_dir()) || (!directory && !full.is_file()) {
            return Err(invalid("Unexpected XPR path type"));
        }
        Ok(full
            .strip_prefix(root)
            .unwrap()
            .to_string_lossy()
            .replace(std::path::MAIN_SEPARATOR, "/"))
    };
    let mut input = ProjectInput {
        schema: 1,
        revision: 1,
        target: target.into(),
        ..Default::default()
    };
    let mut seen = BTreeMap::new();
    let mut design_top = None;
    let mut sim_top = None;
    // An omitted library is encoded as the empty string in the v1 graph digest.
    // Unit::library_name maps it to work for lookup and compiler invocation.
    let default_library = doc
        .root_element()
        .children()
        .find(|n| n.has_tag_name("Configuration"))
        .and_then(|n| attr(n, "DefaultLib"))
        .unwrap_or_default();
    for set in doc.descendants().filter(|x| x.has_tag_name("FileSet")) {
        let name = set.attribute("Name").unwrap_or_default();
        let kind = set.attribute("Type").unwrap_or_default();
        let sim = kind == "SimulationSrcs" || (kind.is_empty() && name.starts_with("sim_"));
        if (sim && target != "simulation") || (!sim && !matches!(kind, "DesignSrcs" | "")) {
            continue;
        }
        let mut library = default_library;
        for option in set
            .children()
            .filter(|x| x.has_tag_name("Config"))
            .flat_map(|c| c.children())
            .filter(|x| x.has_tag_name("Option"))
        {
            let Some(value) = option.attribute("Val").filter(|s| !s.is_empty()) else {
                continue;
            };
            match option.attribute("Name").unwrap_or_default() {
                "TopModule" => {
                    let slot = if sim { &mut sim_top } else { &mut design_top };
                    if slot.as_ref().is_some_and(|v| v != value) {
                        input.issues.push(format!("Conflicting tops in {name}"));
                    }
                    *slot = Some(value.to_owned());
                }
                "Library" => library = value,
                "VerilogDefines" | "VerilogDefine" => input.defines.extend(
                    value
                        .split([' ', ';'])
                        .filter(|x| !x.is_empty())
                        .map(str::to_string),
                ),
                "IncludePath" | "IncludeDirs" => {
                    for raw in value.split(';').map(str::trim).filter(|s| !s.is_empty()) {
                        match resolve(raw, true) {
                            Ok(d) => input.include_dirs.push(d),
                            Err(e) => input.issues.push(format!("Include {raw}: {e}")),
                        }
                    }
                }
                _ => (),
            }
        }
        if library.len() > 128 || name.len() > 256 {
            return Err(invalid("Oversized library or file set"));
        }
        for f in set.children().filter(|x| x.has_tag_name("File")) {
            let Some(raw) = f.attribute("Path") else {
                input.issues.push("File without Path".into());
                continue;
            };
            if matches!(attr(f, "AutoDisabled"), Some("1" | "true"))
                || matches!(attr(f, "IsEnabled"), Some("0" | "false"))
                || matches!(attr(f, "Disabled"), Some("1" | "true"))
            {
                continue;
            }
            let usage: Vec<_> = f
                .descendants()
                .filter(|x| x.attribute("Name") == Some("UsedIn"))
                .filter_map(|x| x.attribute("Val"))
                .flat_map(str::split_whitespace)
                .collect();
            if !usage.is_empty()
                && !usage.contains(&if target == "simulation" {
                    "simulation"
                } else {
                    "synthesis"
                })
            {
                continue;
            }
            let Some(family) = Family::source(Path::new(raw)) else {
                if matches!(raw.rsplit('.').next(), Some("xci" | "bd" | "dcp" | "edf")) {
                    input
                        .issues
                        .push(format!("Unexpanded design artifact: {raw}"));
                }
                continue;
            };
            let path = match resolve(raw, false) {
                Ok(s) => s,
                Err(e) => {
                    input.issues.push(format!("{raw}: {e}"));
                    continue;
                }
            };
            let lib = attr(f, "Library").unwrap_or(library);
            if let Some(prev) = seen.insert(path.clone(), lib) {
                if prev != lib {
                    input
                        .issues
                        .push(format!("Conflicting libraries for {path}"));
                }
                continue;
            }
            if seen.len() > MAX_FILES {
                return Err(invalid("Too many Vivado sources"));
            }
            let language = match family {
                Family::Verilog
                    if path.ends_with(".sv")
                        || path.ends_with(".svh")
                        || attr(f, "FileType") == Some("SystemVerilog") =>
                {
                    "systemverilog"
                }
                Family::Verilog => "verilog",
                Family::Vhdl => "vhdl",
                Family::Bsv => "bsv",
            };
            input.sources.push(Unit {
                path,
                library: lib.into(),
                language: language.into(),
                library_file: false,
                origin: format!("vivado:{name}"),
            });
        }
    }
    input.top = sim_top.or(design_top);
    if input.sources.is_empty() {
        input.issues.push("No enabled HDL sources in XPR".into());
    }
    Ok(input)
}
