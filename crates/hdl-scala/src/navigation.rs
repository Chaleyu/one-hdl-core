//! Syntactic links only. Resolve the nearest workspace before considering packages.
use crate::{Component, Dialect, Member, Scala};
use hdl_core::Workspace;
use lsp_types::*;

type Index = Workspace<Scala>;
type Target<'a> = (&'a Url, &'a Component);

fn contains(r: Range, p: Position) -> bool {
    r.start <= p && p < r.end
}

/// Lookup from a Scala file without an enclosing component.
pub fn resolve<'a>(w: &'a Index, uri: &Url, name: &str) -> Option<Target<'a>> {
    let components = &w.docs.get(uri)?.analysis.components;
    if let Some(m) = components
        .first()
        .filter(|first| components.iter().all(|m| m.dialect == first.dialect))
    {
        return resolve_for(w, uri, name, m.dialect);
    }
    match (
        resolve_for(w, uri, name, Dialect::Chisel),
        resolve_for(w, uri, name, Dialect::SpinalHdl),
    ) {
        (Some(hit), None) | (None, Some(hit)) => Some(hit),
        _ => None,
    }
}

pub fn resolve_for<'a>(
    w: &'a Index,
    uri: &Url,
    name: &str,
    dialect: Dialect,
) -> Option<Target<'a>> {
    let source = &w.docs.get(uri)?.analysis;
    let short = name.rsplit('.').next()?;
    let explicit = name.rsplit_once('.').map(|(pkg, _)| pkg);
    let files = w.names.get(short)?;
    let owner = w.owner(uri);
    let mut best = 0;
    let mut found = None;
    for url in files.keys() {
        if uri != url && (w.owner(url) != owner || (owner.is_none() && w.has_roots())) {
            continue;
        }
        let doc = &w.docs.get(url)?.analysis;
        let package = &doc.package;
        let imported = source.imports.iter().any(|path| {
            path.rsplit_once('.').is_some_and(|(pkg, item)| {
                pkg == package && (item == short || matches!(item, "_" | "*"))
            })
        });
        let priority = if let Some(pkg) = explicit {
            if package != pkg {
                continue;
            }
            4
        } else if uri == url {
            4
        } else if imported {
            3
        } else if source.package == *package {
            2
        } else {
            continue;
        };
        for m in doc
            .components
            .iter()
            .filter(|m| m.name == short && m.dialect == dialect)
        {
            if priority > best {
                best = priority;
                found = Some((url, m))
            } else if priority == best {
                found = None
            }
        }
    }
    found
}

fn unique<'a>(m: &'a Component, name: &str) -> Option<&'a Member> {
    let mut found = m.members.iter().filter(|f| f.name == name);
    let f = found.next()?;
    found.next().is_none().then_some(f)
}

// Walk the receiver of child.io.field, following named bundles and instances.
fn receiver<'a>(w: &'a Index, mut at: Target<'a>, path: &str) -> Option<(Target<'a>, String)> {
    let mut prefix = String::new();
    for part in path
        .split('.')
        .filter(|part| !part.is_empty() && *part != "this")
    {
        prefix.push_str(part);
        let f = unique(at.1, &prefix)?;
        if let Some(name) = &f.target {
            at = resolve_for(w, at.0, name, at.1.dialect)?;
            prefix.clear();
        } else if matches!(f.kind, "io" | "area" | "clockingArea" | "stateMachine") {
            prefix.push('.')
        } else {
            return None;
        }
    }
    Some((at, prefix))
}

struct Hit<'a> {
    at: Target<'a>,
    member: Option<&'a Member>,
    origin: Range,
}

fn lookup<'a>(w: &'a Index, p: &TextDocumentPositionParams) -> Option<Hit<'a>> {
    let (uri, doc) = w.docs.get_key_value(&p.text_document.uri)?;
    let m = doc
        .analysis
        .components
        .iter()
        .rev()
        .find(|m| contains(m.range, p.position))?;
    if contains(m.selection, p.position) {
        return Some(Hit {
            at: (uri, m),
            member: None,
            origin: m.selection,
        });
    }
    for f in &m.members {
        if contains(f.selection, p.position) {
            return Some(Hit {
                at: (uri, m),
                member: Some(f),
                origin: f.selection,
            });
        }
        if let Some(range) = f.target_range.filter(|r| contains(*r, p.position)) {
            return Some(Hit {
                at: resolve_for(w, uri, f.target.as_ref()?, m.dialect)?,
                member: None,
                origin: range,
            });
        }
    }
    let src = doc.source();
    let (n, name) = src.token(p.position)?;
    if n.kind() != "identifier" {
        return None;
    }
    let mut path = "";
    if let Some(parent) = n.parent().filter(|node| {
        node.kind() == "field_expression" && node.child_by_field_name("field") == Some(n)
    }) {
        path = src.slice(parent.child_by_field_name("value")?);
    }
    let (at, prefix) = receiver(w, (uri, m), path)?;
    let member = unique(at.1, &format!("{prefix}{name}"))?;
    Some(Hit {
        at,
        member: Some(member),
        origin: src.range(n),
    })
}

pub fn definition(w: &Index, p: &TextDocumentPositionParams) -> Option<Location> {
    let hit = lookup(w, p)?;
    Some(Location::new(
        hit.at.0.clone(),
        hit.member.map_or(hit.at.1.selection, |f| f.selection),
    ))
}

pub fn hover(w: &Index, p: &TextDocumentPositionParams) -> Option<Hover> {
    let hit = lookup(w, p)?;
    let m = hit.at.1;
    let value = if let Some(f) = hit.member {
        f.description()
    } else {
        let params = m
            .members
            .iter()
            .filter(|f| f.kind == "parameter")
            .map(Member::description)
            .collect::<Vec<_>>()
            .join(", ");
        format!("class {}({params}) extends {}", m.name, m.base)
    };
    Some(Hover {
        range: Some(hit.origin),
        contents: HoverContents::Scalar(MarkedString::LanguageString(LanguageString {
            language: "scala".into(),
            value,
        })),
    })
}

pub fn completion(w: &Index, p: &TextDocumentPositionParams) -> Option<Vec<CompletionItem>> {
    let (uri, doc) = w.docs.get_key_value(&p.text_document.uri)?;
    let src = doc.source();
    let line = src.line_prefix(p.position)?;
    let ident = |c: char| c.is_alphanumeric() || matches!(c, '_' | '$');
    let before = line.trim_end_matches(ident);
    if let Some((token, _)) = src.token(p.position) {
        if matches!(
            token.kind(),
            "comment" | "block_comment" | "string" | "string_literal"
        ) {
            return None;
        }
    }
    let enclosing = doc
        .analysis
        .components
        .iter()
        .rev()
        .find(|m| m.range.start <= p.position && p.position <= m.range.end);
    if before.ends_with("new ") {
        let dialect = enclosing.map(|m| m.dialect).or_else(|| {
            let imports = &doc.analysis.imports;
            match (
                imports.iter().any(|i| i.starts_with("chisel3.")),
                imports.iter().any(|i| i.starts_with("spinal.core.")),
            ) {
                (true, false) => Some(Dialect::Chisel),
                (false, true) => Some(Dialect::SpinalHdl),
                _ => None,
            }
        })?;
        return Some(
            w.names
                .keys()
                .filter_map(|name| {
                    let (_, m) = resolve_for(w, uri, name, dialect)?;
                    if before.ends_with("Module(new ") && m.kind != "module" {
                        return None;
                    }
                    let args = m
                        .members
                        .iter()
                        .filter(|f| f.kind == "parameter" && f.expression.is_empty())
                        .map(|f| f.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", ");
                    Some(CompletionItem {
                        label: name.clone(),
                        detail: Some(format!("{} {}", m.dialect.label(), m.base)),
                        kind: Some(CompletionItemKind::CLASS),
                        insert_text: Some(format!("{name}({args})")),
                        ..Default::default()
                    })
                })
                .collect(),
        );
    }
    let m = enclosing?;
    let path = before
        .strip_suffix('.')?
        .rsplit(|c| !ident(c) && c != '.')
        .next()?;
    if path.is_empty() {
        return None;
    }
    let ((_, target), prefix) = receiver(w, (uri, m), path)?;
    Some(
        target
            .members
            .iter()
            .filter_map(|f| {
                let label = f.name.strip_prefix(&prefix)?;
                if label.contains('.') || (target.kind == "bundle" && f.kind == "parameter") {
                    return None;
                }
                Some(CompletionItem {
                    label: label.into(),
                    detail: Some(f.description()),
                    kind: Some(CompletionItemKind::FIELD),
                    ..Default::default()
                })
            })
            .collect(),
    )
}

fn item(w: &Index, uri: &Url, m: &Component) -> CallHierarchyItem {
    CallHierarchyItem {
        name: m.name.clone(),
        kind: SymbolKind::MODULE,
        tags: None,
        detail: Some(format!("{} {}", m.dialect.label(), m.base)),
        uri: uri.clone(),
        range: m.range,
        selection_range: m.selection,
        data: Some(w.docs[uri].version().into()),
    }
}

pub fn prepare(w: &Index, p: &TextDocumentPositionParams) -> Option<CallHierarchyItem> {
    let hit = lookup(w, p)?;
    let (u, m) = if let Some(f) = hit.member {
        resolve_for(w, hit.at.0, f.target.as_ref()?, hit.at.1.dialect)?
    } else {
        hit.at
    };
    (m.kind == "module").then(|| item(w, u, m))
}

fn current<'a>(w: &'a Index, i: &CallHierarchyItem) -> Option<&'a Component> {
    let doc = w.docs.get(&i.uri)?;
    if i.data.as_ref()?.as_i64()? != doc.version() as i64 {
        return None;
    }
    doc.analysis
        .components
        .iter()
        .find(|m| m.name == i.name && m.selection == i.selection_range && m.kind == "module")
}

pub fn outgoing(w: &Index, i: &CallHierarchyItem) -> Vec<CallHierarchyOutgoingCall> {
    let mut results: Vec<CallHierarchyOutgoingCall> = vec![];
    let Some(m) = current(w, i) else {
        return results;
    };
    for f in m.members.iter().filter(|f| f.kind == "instance") {
        let (Some(target), Some(range)) = (&f.target, f.target_range) else {
            continue;
        };
        let Some((uri, child)) = resolve_for(w, &i.uri, target, m.dialect) else {
            continue;
        };
        if child.kind != "module" {
            continue;
        }
        if let Some(edge) = results
            .iter_mut()
            .find(|e| e.to.uri == *uri && e.to.selection_range == child.selection)
        {
            edge.from_ranges.push(range)
        } else {
            results.push(CallHierarchyOutgoingCall {
                to: item(w, uri, child),
                from_ranges: vec![range],
            })
        }
    }
    results
}

pub fn incoming(w: &Index, i: &CallHierarchyItem) -> Vec<CallHierarchyIncomingCall> {
    let mut results = vec![];
    if current(w, i).is_none() {
        return results;
    }
    for uri in w.callers.get(&i.name).into_iter().flatten() {
        for m in &w.docs[uri].analysis.components {
            let from = item(w, uri, m);
            for edge in outgoing(w, &from) {
                if edge.to.uri == i.uri && edge.to.selection_range == i.selection_range {
                    results.push(CallHierarchyIncomingCall {
                        from: from.clone(),
                        from_ranges: edge.from_ranges,
                    })
                }
            }
        }
    }
    results
}

pub fn references(w: &Index, p: &ReferenceParams) -> Option<Vec<Location>> {
    let pos = &p.text_document_position;
    let decl = prepare(w, pos)?;
    let mut refs = vec![];
    if p.context.include_declaration {
        refs.push(Location::new(decl.uri.clone(), decl.selection_range))
    }
    for edge in incoming(w, &decl) {
        refs.extend(
            edge.from_ranges
                .into_iter()
                .map(|r| Location::new(edge.from.uri.clone(), r)),
        )
    }
    Some(refs)
}
