//! Versioned, read-only Scala ↔ RTL queries. No path in a comment is ever opened.
use hdl_core::{Analysis, Document, Workspace};
use hdl_scala::{mapping, Scala};
use hdl_verilog::Verilog;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashMap};
use std::path::{Component, Path};
use tower_lsp::{
    jsonrpc::{Error, Result},
    lsp_types::{Location, Position, Range, Url},
};

#[derive(Clone, Deserialize)]
pub struct Snapshot {
    pub uri: Url,
    pub version: i32,
    pub sha256: String,
}

#[derive(Deserialize)]
pub struct Request {
    pub scala: Snapshot,
    pub rtl: Snapshot,
    pub uri: Url,
    pub position: Position,
}

fn checked<'a, A: Analysis>(w: &'a Workspace<A>, expected: &Snapshot) -> Result<&'a Document<A>> {
    let doc = w
        .docs
        .get(&expected.uri)
        .ok_or_else(|| Error::invalid_params("Document not indexed"))?;
    if doc.version() != expected.version
        || format!("{:x}", Sha256::digest(doc.source().text())) != expected.sha256
    {
        return Err(Error::invalid_params("Source map snapshot is stale"));
    }
    Ok(doc)
}

fn matches_source<'a>(
    candidates: impl Iterator<Item = &'a Url>,
    uri: &Url,
    file: &str,
) -> Result<bool> {
    let normalized = file.replace('\\', "/");
    let path = Path::new(&normalized);
    let matches = |u: &Url| u.to_file_path().is_ok_and(|p| p.ends_with(path));
    if path.components().any(|p| p == Component::ParentDir) || !matches(uri) {
        return Ok(false);
    }
    let mut found = false;
    for candidate in candidates {
        if candidate == uri {
            found = true;
        } else if matches(candidate) {
            return Err(Error::invalid_params(
                "Ambiguous Scala path in RTL locations",
            ));
        }
    }
    Ok(found)
}

fn code_span(line: u32, text: &str) -> Option<(Position, Position)> {
    let code = text.trim();
    if code.is_empty() {
        return None;
    }
    let indent = &text[..text.len() - text.trim_start().len()];
    let start = indent.encode_utf16().count() as u32;
    let end = start + code.encode_utf16().count() as u32;
    Some((Position::new(line, start), Position::new(line, end)))
}

pub fn query(
    scala: &Workspace<Scala>,
    sv: &Workspace<Verilog>,
    q: Request,
) -> Result<serde_json::Value> {
    // A pair-only request has no build input list. Keep the root-wide
    // ambiguity check, even when the caller supplied a valid digest.
    let root = scala.owner(&q.scala.uri);
    let candidates = scala.docs.keys().filter(|u| scala.owner(u) == root);
    let locations = locate(scala, sv, &q, candidates)?;
    Ok(
        serde_json::json!({"schema":1,"uri":q.uri,"scalaVersion":q.scala.version,"rtlVersion":q.rtl.version,"locations":locations}),
    )
}

pub fn locate<'a>(
    scala: &Workspace<Scala>,
    sv: &Workspace<Verilog>,
    q: &Request,
    candidates: impl Iterator<Item = &'a Url> + Clone,
) -> Result<Vec<Location>> {
    let forward = q.uri == q.scala.uri;
    if !forward && q.uri != q.rtl.uri {
        return Err(Error::invalid_params("Origin is outside this source map"));
    }
    if scala.owner(&q.scala.uri) != sv.owner(&q.rtl.uri)
        || (scala.has_roots() && scala.owner(&q.scala.uri).is_none())
    {
        return Err(Error::invalid_params("Source map crosses workspace roots"));
    }
    let src = checked(scala, &q.scala)?;
    let rtl = checked(sv, &q.rtl)?;
    let (origin, target) = if forward {
        (src.source(), &q.rtl)
    } else {
        (rtl.source(), &q.scala)
    };
    if origin.line_prefix(q.position).is_none() {
        return Err(Error::invalid_params("Invalid source position"));
    }
    let mut matching = HashMap::new();
    let mut ranges = BTreeSet::new();
    for comment in &rtl.analysis.scala_comments {
        if !forward && comment.start.line != q.position.line {
            continue;
        }
        let Some((node, text)) = rtl.source().token(comment.start) else {
            continue;
        };
        if node.kind() != "one_line_comment" {
            continue;
        }
        let Some(prefix) = rtl.source().line_prefix(comment.start) else {
            continue;
        };
        let Some(rtl_span) = code_span(comment.start.line, prefix) else {
            continue;
        };
        for mapping::Annotation { file, line, column } in mapping::annotations(text) {
            if forward && line != q.position.line {
                continue;
            }
            let matches = if let Some(value) = matching.get(file) {
                *value
            } else {
                let value = matches_source(candidates.clone(), &q.scala.uri, file)?;
                matching.insert(file, value);
                value
            };
            if !matches {
                continue;
            }
            let scala_span = if let Some(col) = column {
                let pos = Position::new(line, col);
                src.source().line_prefix(pos).map(|_| (pos, pos))
            } else {
                src.source()
                    .line_text(line)
                    .and_then(|text| code_span(line, text))
            };
            if let Some(scala_span) = scala_span {
                ranges.insert(if forward { rtl_span } else { scala_span });
            }
        }
    }
    let locations = ranges
        .into_iter()
        .map(|(start, end)| Location::new(target.uri.clone(), Range::new(start, end)))
        .collect::<Vec<_>>();
    Ok(locations)
}
