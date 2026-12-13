pub use crate::completion::completion;
use crate::{catalog::COMMANDS, Command, Tcl};
use hdl_core::Workspace;
use lsp_types::*;
use std::path::{Component, Path};

pub(crate) fn same_root(w: &Workspace<Tcl>, from: &Url, to: &Url) -> bool {
    from == to || !w.has_roots() || (w.owner(from).is_some() && w.owner(from) == w.owner(to))
}

fn contains(r: Range, p: Position) -> bool {
    r.start <= p && p < r.end
}

fn declaration(w: &Workspace<Tcl>, uri: &Url, name: &str) -> Option<Location> {
    let mut result = None;
    for u in w.names.get(name)?.keys().filter(|u| same_root(w, uri, u)) {
        for proc in w.docs[u]
            .analysis
            .procedures
            .iter()
            .filter(|proc| proc.name == name)
        {
            if result.is_some() {
                return None;
            }
            result = Some(Location::new(u.clone(), proc.selection));
        }
    }
    result
}

// Match a script-relative literal path only against an already indexed URI.
// Tcl can change its working directory, so this is a navigation hint.
pub fn script_target(w: &Workspace<Tcl>, uri: &Url, c: &Command) -> Option<Location> {
    if !c.literal_name || c.dynamic || !matches!(c.name.as_str(), "source" | "read_xdc") {
        return None;
    }
    let [arg] = c.arguments.as_slice() else {
        return None;
    };
    let text = arg.literal.as_deref()?;
    if text.starts_with(['-', '~']) || text.contains(['$', '[', ']', '\\', '*', '?']) {
        return None;
    }
    let path = Path::new(text);
    if path
        .components()
        .any(|c| !matches!(c, Component::Normal(_) | Component::CurDir))
    {
        return None;
    }
    let target = Url::from_file_path(uri.to_file_path().ok()?.parent()?.join(path)).ok()?;
    (same_root(w, uri, &target) && w.docs.contains_key(&target))
        .then(|| Location::new(target, Range::default()))
}

pub fn definition(w: &Workspace<Tcl>, p: &TextDocumentPositionParams) -> Option<Location> {
    let uri = &p.text_document.uri;
    let doc = &w.docs.get(uri)?.analysis;
    if let Some(proc) = doc
        .procedures
        .iter()
        .find(|proc| contains(proc.selection, p.position))
    {
        return Some(Location::new(uri.clone(), proc.selection));
    }
    let cmd = doc
        .commands
        .iter()
        .find(|c| contains(c.range, p.position))?;
    if !contains(cmd.selection, p.position) {
        return script_target(w, uri, cmd);
    }
    if cmd.literal_name {
        declaration(w, uri, &cmd.name)
    } else {
        None
    }
}

pub fn references(w: &Workspace<Tcl>, params: &ReferenceParams) -> Option<Vec<Location>> {
    let p = &params.text_document_position;
    let uri = &p.text_document.uri;
    let doc = &w.docs.get(uri)?.analysis;
    let mut result = vec![];
    if let Some(target) = doc
        .constraints
        .iter()
        .find(|c| contains(c.port_range, p.position))
    {
        for (u, d) in &w.docs {
            if same_root(w, uri, u) {
                for c in d
                    .analysis
                    .constraints
                    .iter()
                    .filter(|c| c.port == target.port)
                {
                    result.push(Location::new(u.clone(), c.port_range));
                }
            }
        }
    } else {
        let loc = definition(w, p)?;
        let proc = w.docs[&loc.uri]
            .analysis
            .procedures
            .iter()
            .find(|s| s.selection == loc.range)?;
        if params.context.include_declaration {
            result.push(loc.clone())
        }
        if declaration(w, uri, &proc.name) == Some(loc) {
            for (u, d) in &w.docs {
                if same_root(w, uri, u) {
                    for c in d
                        .analysis
                        .commands
                        .iter()
                        .filter(|c| c.literal_name && c.name == proc.name)
                    {
                        result.push(Location::new(u.clone(), c.selection));
                    }
                }
            }
        }
    }
    result.sort_by(|a, b| (&a.uri, a.range.start).cmp(&(&b.uri, b.range.start)));
    Some(result)
}

pub fn hover(w: &Workspace<Tcl>, p: &TextDocumentPositionParams) -> Option<Hover> {
    let uri = &p.text_document.uri;
    let doc = w.docs.get(uri)?;
    let plain = |range, value| {
        Some(Hover {
            range: Some(range),
            contents: HoverContents::Scalar(MarkedString::String(value)),
        })
    };
    if let Some(c) = doc
        .analysis
        .constraints
        .iter()
        .find(|c| contains(c.port_range, p.position))
    {
        let mut info = vec![c.port.clone()];
        for (key, v) in [
            ("PACKAGE_PIN", &c.package_pin),
            ("IOSTANDARD", &c.iostandard),
            ("Clock", &c.clock_name),
            ("Period (ns)", &c.period_ns),
        ] {
            if let Some(value) = v {
                info.push(format!("{key} {value}"))
            }
        }
        return plain(c.port_range, info.join("\n\n"));
    }
    if let Some(loc) = definition(w, p) {
        if let Some(proc) = w.docs[&loc.uri]
            .analysis
            .procedures
            .iter()
            .find(|s| s.selection == loc.range)
        {
            return plain(
                doc.source().range(doc.source().token(p.position)?.0),
                format!("proc {} {{ {} }}", proc.name, proc.parameters.join(" ")),
            );
        }
    }
    let (node, name) = doc.source().token(p.position)?;
    let parent = node.parent()?;
    if parent.kind() != "command" || parent.child_by_field_name("name") != Some(node) {
        return None;
    }
    let entry = COMMANDS.get(name)?;
    plain(
        doc.source().range(node),
        format!("{}  {}", name, entry.flags.join(" ")),
    )
}
