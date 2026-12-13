//! A build records exact input/output groups. Editor jumps never open a path
//! taken from an RTL comment or add generated files to the compilation graph.
use crate::source_map::{self, Request, Snapshot};
use hdl_core::{Analysis, Document, Workspace};
use hdl_scala::Scala;
use hdl_verilog::Verilog;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Read},
    path::{Component, Path, PathBuf},
};
use tower_lsp::lsp_types::{Location, TextDocumentPositionParams, Url};

const MANIFEST: &str = ".onehdl-map.json";
const LIMIT: usize = 2 << 20;
const BUDGET: usize = 16 << 20;
const MAX_FILES: usize = 256;

#[derive(Serialize, Deserialize)]
struct File {
    path: String,
    sha256: String,
}
#[derive(Serialize, Deserialize)]
struct Group {
    rtl: File,
    scala: Vec<File>,
}
#[derive(Serialize, Deserialize)]
struct Manifest {
    schema: u32,
    groups: Vec<Group>,
}

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, "Expected workspace-relative .v/.sv output followed by its .scala inputs (2 MiB/file, 16 MiB and 256 files total)")
}

fn read(root: &Path, relative: &Path, budget: &mut usize) -> io::Result<String> {
    if relative.as_os_str().is_empty()
        || relative
            .components()
            .any(|c| !matches!(c, Component::Normal(_)))
    {
        return Err(invalid());
    }
    let path = root.join(relative);
    if path.canonicalize()? != path || !path.is_file() {
        return Err(invalid());
    }
    let mut text = String::new();
    let limit = LIMIT.min(*budget);
    fs::File::open(path)?
        .take(limit as u64 + 1)
        .read_to_string(&mut text)?;
    if text.len() > limit {
        return Err(invalid());
    }
    *budget -= text.len();
    Ok(text)
}

fn is_rtl(path: &Path) -> bool {
    matches!(path.extension().and_then(|s| s.to_str()), Some("v" | "sv"))
}

/// Print a portable record to stdout. The build chooses where to persist it.
pub fn record(root: &Path, files: &[PathBuf]) -> io::Result<String> {
    if !(2..=MAX_FILES).contains(&files.len()) {
        return Err(invalid());
    }
    let root = root.canonicalize()?;
    let mut budget = BUDGET;
    let mut groups: Vec<Group> = Vec::new();
    for file in files {
        let text = read(&root, file, &mut budget)?;
        let item = File {
            path: file
                .to_str()
                .ok_or_else(invalid)?
                .replace(std::path::MAIN_SEPARATOR, "/"),
            sha256: format!("{:x}", Sha256::digest(text)),
        };
        if is_rtl(file) {
            groups.push(Group {
                rtl: item,
                scala: vec![],
            });
        } else if file.extension().is_some_and(|s| s == "scala") {
            groups.last_mut().ok_or_else(invalid)?.scala.push(item);
        } else {
            return Err(invalid());
        }
    }
    if groups.iter().any(|g| g.scala.is_empty()) {
        return Err(invalid());
    }
    let json = serde_json::to_string_pretty(&Manifest { schema: 1, groups })?;
    if json.len() > LIMIT {
        return Err(invalid());
    }
    Ok(json)
}

fn load<A: Analysis>(
    root: &Url,
    index: &mut Workspace<A>,
    file: &File,
    budget: &mut usize,
) -> Option<Snapshot> {
    let dir = root.to_file_path().ok()?;
    let uri = Url::from_file_path(dir.join(&file.path)).ok()?;
    if index.owner(&uri)? != root {
        return None;
    }
    let text = read(&dir.canonicalize().ok()?, Path::new(&file.path), budget).ok()?;
    if format!("{:x}", Sha256::digest(&text)) != file.sha256 {
        return None;
    }
    if let Some(current) = index.docs.get(&uri) {
        if current.source().text() != text {
            return None;
        }
    } else {
        index.insert(uri.clone(), Document::parse(text, 0)?.0);
    }
    Some(Snapshot {
        version: index.docs[&uri].version(),
        uri,
        sha256: file.sha256.clone(),
    })
}

pub fn implementations(
    mut scala: Workspace<Scala>,
    mut rtl: Workspace<Verilog>,
    p: TextDocumentPositionParams,
) -> Option<Vec<Location>> {
    let origin = p.text_document.uri;
    let root = scala.owner(&origin)?.clone();
    let dir = root.to_file_path().ok()?;
    let origin_path = origin.to_file_path().ok()?;
    let relative = origin_path.strip_prefix(&dir).ok()?;
    let mut budget = BUDGET;
    let mut manifest_limit = LIMIT;
    let json = read(
        &dir.canonicalize().ok()?,
        Path::new(MANIFEST),
        &mut manifest_limit,
    )
    .ok()?;
    let manifest: Manifest = serde_json::from_str(&json).ok()?;
    if manifest.schema != 1
        || manifest
            .groups
            .iter()
            .map(|g| 1 + g.scala.len())
            .sum::<usize>()
            > MAX_FILES
    {
        return None;
    }
    // One output has one input scope. Repeated groups must not be able to
    // split an ambiguous basename into two apparently unique matches.
    let mut outputs = BTreeMap::<PathBuf, Group>::new();
    for group in manifest.groups {
        if group.scala.is_empty() {
            return None;
        }
        if let Some(existing) = outputs.get_mut(Path::new(&group.rtl.path)) {
            if existing.rtl.sha256 != group.rtl.sha256 {
                return None;
            }
            existing.scala.extend(group.scala);
        } else {
            outputs.insert(PathBuf::from(&group.rtl.path), group);
        }
    }
    let mut hits = vec![];
    for (output, group) in outputs {
        if output != relative && !group.scala.iter().any(|s| Path::new(&s.path) == relative) {
            continue;
        }
        if !is_rtl(&output) || group.scala.iter().any(|s| !s.path.ends_with(".scala")) {
            return None;
        }
        let target = load(&root, &mut rtl, &group.rtl, &mut budget)?;
        let inputs = group
            .scala
            .iter()
            .map(|f| load(&root, &mut scala, f, &mut budget))
            .collect::<Option<Vec<_>>>()?;
        for source in &inputs {
            if origin != source.uri && origin != target.uri {
                continue;
            }
            let query = Request {
                scala: source.clone(),
                rtl: target.clone(),
                uri: origin.clone(),
                position: p.position,
            };
            let candidates = inputs.iter().map(|input| &input.uri);
            hits.extend(source_map::locate(&scala, &rtl, &query, candidates).ok()?);
        }
    }
    hits.sort_by(|a, b| {
        (&a.uri, a.range.start, a.range.end).cmp(&(&b.uri, b.range.start, b.range.end))
    });
    hits.dedup();
    Some(hits)
}
