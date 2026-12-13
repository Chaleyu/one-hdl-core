mod members;
use hdl_core::{Document, Workspace};
use hdl_verilog::{contains, Module, Verilog};
use members::{member, Kind};
use tower_lsp::lsp_types::*;

type Index = Workspace<Verilog>;

pub fn structure(module: &Module) -> serde_json::Value {
    serde_json::json!({
        "kind":module.kind, "name":module.name, "selection":module.selection,
        "range":module.range, "parameters":module.parameters, "ports":module.ports,
        "instances":module.instances, "parameterDetails":module.parameter_details,
        "portDetails":module.port_details
    })
}

pub fn supports(d: &TextDocumentItem) -> bool {
    matches!(
        d.language_id.to_ascii_lowercase().as_str(),
        "verilog" | "systemverilog"
    ) || matches!(
        d.uri.path().rsplit('.').next(),
        Some("v" | "vh" | "vl" | "sv" | "svh")
    )
}

pub fn symbols(doc: &Document<Verilog>) -> Vec<DocumentSymbol> {
    let mut result = doc.symbols.clone();
    for (s, m) in result.iter_mut().zip(&doc.analysis.modules) {
        s.children = Some(
            m.instances
                .iter()
                .map(|i| {
                    #[allow(deprecated)]
                    DocumentSymbol {
                        name: i.name.clone(),
                        detail: Some(i.target.clone()),
                        kind: SymbolKind::OBJECT,
                        range: i.range,
                        selection_range: i.selection,
                        tags: None,
                        deprecated: None,
                        children: None,
                    }
                })
                .collect(),
        );
    }
    result
}

fn resolve<'a>(w: &'a Index, uri: &Url, name: &str) -> Option<(&'a Url, &'a Module)> {
    let loc = w.definition(uri, name)?;
    let (uri, doc) = w.docs.get_key_value(&loc.uri)?;
    Some((
        uri,
        doc.analysis
            .modules
            .iter()
            .find(|m| m.selection == loc.range)?,
    ))
}

// Only module declarations and instantiation types are module references.
fn target<'a>(w: &'a Index, p: &TextDocumentPositionParams) -> Option<(&'a str, Range)> {
    let doc = w.docs.get(&p.text_document.uri)?;
    for m in &doc.analysis.modules {
        if contains(m.selection, p.position) {
            return Some((&m.name, m.selection));
        }
        for i in &m.instances {
            if contains(i.target_range, p.position) || contains(i.selection, p.position) {
                return Some((&i.target, i.target_range));
            }
        }
    }
    None
}

pub fn definition(w: &Index, p: &TextDocumentPositionParams) -> Option<Location> {
    if let Some(binding) = member(w, p) {
        return Some(binding.declaration());
    }
    let uri = &p.text_document.uri;
    if let Some(local) = w
        .docs
        .get(uri)?
        .analysis
        .modules
        .iter()
        .find_map(|m| m.locals.definition(p.position))
    {
        return (!contains(local.selection, p.position))
            .then(|| Location::new(uri.clone(), local.selection));
    }
    w.definition(uri, target(w, p)?.0)
}

pub fn hover(w: &Index, p: &TextDocumentPositionParams) -> Option<Hover> {
    let (range, value) = if let Some(binding) = member(w, p) {
        (binding.origin, binding.description())
    } else {
        let (name, range) = target(w, p)?;
        let (_, m) = resolve(w, &p.text_document.uri, name)?;
        (range, m.instantiate())
    };
    Some(Hover {
        range: Some(range),
        contents: HoverContents::Scalar(MarkedString::LanguageString(LanguageString {
            language: "systemverilog".into(),
            value,
        })),
    })
}

pub fn completion(w: &Index, p: &TextDocumentPositionParams) -> Option<Vec<CompletionItem>> {
    let uri = &p.text_document.uri;
    let doc = w.docs.get(uri)?;
    for m in &doc.analysis.modules {
        for i in &m.instances {
            let context = if i
                .parameter_bindings
                .range
                .is_some_and(|r| contains(r, p.position))
            {
                Some((Kind::Parameter, &i.parameter_bindings))
            } else if contains(i.range, p.position) {
                Some((Kind::Port, &i.port_bindings))
            } else {
                None
            };
            if let Some((kind, bindings)) = context {
                if bindings.mixed
                    || bindings
                        .arguments
                        .iter()
                        .any(|r| r.start <= p.position && p.position <= r.end)
                {
                    return None;
                }
                let prefix = doc
                    .source()
                    .line_prefix(p.position)?
                    .trim_end_matches(|c: char| {
                        c.is_ascii_alphanumeric() || matches!(c, '_' | '$')
                    });
                let dot = match prefix.trim_end().chars().last() {
                    Some('.') => "",
                    Some('(' | ',') => ".",
                    _ => return None,
                };
                let (_, decl) = resolve(w, uri, &i.target)?;
                return Some(
                    kind.entries(decl)
                        .iter()
                        .enumerate()
                        .filter(|(_, port)| !bindings.names.iter().any(|b| &b.name == *port))
                        .map(|(idx, port)| CompletionItem {
                            label: port.clone(),
                            kind: Some(CompletionItemKind::FIELD),
                            detail: Some(kind.detail(decl, idx)),
                            insert_text: Some(format!("{dot}{port}({port})")),
                            ..Default::default()
                        })
                        .collect(),
                );
            }
        }
    }
    Some(
        w.names
            .keys()
            .filter_map(|name| {
                let (_, decl) = resolve(w, uri, name)?;
                Some(CompletionItem {
                    label: name.clone(),
                    kind: Some(if decl.kind == "interface" {
                        CompletionItemKind::INTERFACE
                    } else {
                        CompletionItemKind::MODULE
                    }),
                    detail: Some(format!("Instantiate {}", decl.kind)),
                    insert_text: Some(decl.instantiate()),
                    ..Default::default()
                })
            })
            .collect(),
    )
}

pub fn connect_ports(w: &Index, p: CodeActionParams, versioned: bool) -> Option<CodeAction> {
    if let Some(only) = p.context.only {
        if !only
            .iter()
            .any(|kind| matches!(kind.as_str(), "refactor" | "refactor.rewrite" | ""))
        {
            return None;
        }
    }
    let uri = p.text_document.uri;
    let doc = w.docs.get(&uri)?;
    let i = doc
        .analysis
        .modules
        .iter()
        .flat_map(|m| &m.instances)
        .find(|i| contains(i.range, p.range.start) || contains(i.target_range, p.range.start))?;
    let (_, decl) = resolve(w, &uri, &i.target)?;
    let missing = decl.missing_ports(i)?;
    let range = if let Some(range) = i.empty {
        range
    } else {
        let pos = i.port_bindings.append_after?.end;
        Range::new(pos, pos)
    };
    let line = doc.source().line_prefix(range.start)?;
    let indent = &line[..line.len() - line.trim_start().len()];
    let eol = if doc.source().text().contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let padding = if i.empty.is_some() || range.start.line == i.selection.start.line {
        "    "
    } else {
        ""
    };
    let prefix = format!("{eol}{indent}{padding}");
    let connections = missing
        .iter()
        .map(|name| format!(".{name}({name})"))
        .collect::<Vec<_>>()
        .join(&format!(",{prefix}"));
    let new_text = if i.empty.is_some() {
        format!("{prefix}{connections}{eol}{indent}")
    } else {
        format!(",{prefix}{connections}")
    };
    let text_edit = TextEdit { range, new_text };
    let mut edit = WorkspaceEdit::default();
    if versioned {
        edit.document_changes = Some(DocumentChanges::Edits(vec![TextDocumentEdit {
            text_document: OptionalVersionedTextDocumentIdentifier::new(uri, doc.version()),
            edits: vec![OneOf::Left(text_edit)],
        }]));
    } else {
        edit.changes = Some([(uri, vec![text_edit])].into());
    }
    Some(CodeAction {
        title: format!("Connect ports of {}: {}", i.name, missing.join(", ")),
        kind: Some(CodeActionKind::REFACTOR_REWRITE),
        edit: Some(edit),
        ..Default::default()
    })
}

fn item(uri: &Url, m: &Module) -> CallHierarchyItem {
    CallHierarchyItem {
        name: m.name.clone(),
        kind: if m.kind == "interface" {
            SymbolKind::INTERFACE
        } else {
            SymbolKind::MODULE
        },
        uri: uri.clone(),
        range: m.range,
        selection_range: m.selection,
        detail: None,
        tags: None,
        data: None,
    }
}

pub fn prepare(w: &Index, p: &TextDocumentPositionParams) -> Option<CallHierarchyItem> {
    let (uri, m) = resolve(w, &p.text_document.uri, target(w, p)?.0)?;
    Some(item(uri, m))
}

pub fn incoming(w: &Index, to: CallHierarchyItem) -> Vec<CallHierarchyIncomingCall> {
    let mut calls = vec![];
    for uri in w.callers.get(&to.name).into_iter().flatten() {
        let doc = &w.docs[uri];
        if w.definition(uri, &to.name)
            .is_none_or(|loc| loc.uri != to.uri || loc.range != to.selection_range)
        {
            continue;
        }
        for m in &doc.analysis.modules {
            let mut ranges: Vec<_> = m
                .instances
                .iter()
                .filter(|i| i.target == to.name)
                .map(|i| i.target_range)
                .collect();
            ranges.dedup();
            if !ranges.is_empty() {
                calls.push(CallHierarchyIncomingCall {
                    from: item(uri, m),
                    from_ranges: ranges,
                })
            }
        }
    }
    calls
}

pub fn outgoing(w: &Index, from: CallHierarchyItem) -> Vec<CallHierarchyOutgoingCall> {
    let mut calls: Vec<CallHierarchyOutgoingCall> = vec![];
    if let Some((url, m)) = resolve(w, &from.uri, &from.name) {
        if *url != from.uri || from.selection_range != m.selection {
            return calls;
        }
        for i in &m.instances {
            let Some((uri, decl)) = resolve(w, &from.uri, &i.target) else {
                continue;
            };
            if let Some(call) = calls.iter_mut().find(|c| c.to.name == i.target) {
                if call.from_ranges.last() != Some(&i.target_range) {
                    call.from_ranges.push(i.target_range)
                }
            } else {
                calls.push(CallHierarchyOutgoingCall {
                    to: item(uri, decl),
                    from_ranges: vec![i.target_range],
                })
            }
        }
    }
    calls
}

pub fn references(w: &Index, p: ReferenceParams) -> Option<Vec<Location>> {
    let pos = &p.text_document_position;
    if let Some(binding) = member(w, pos) {
        return Some(binding.references(w, p.context.include_declaration));
    }
    let uri = &pos.text_document.uri;
    for m in &w.docs.get(uri)?.analysis.modules {
        if let Some(local) = m.locals.definition(pos.position) {
            let mut ranges = m.locals.references(local);
            if p.context.include_declaration {
                ranges.insert(0, local.selection)
            }
            return Some(
                ranges
                    .into_iter()
                    .map(|r| Location::new(uri.clone(), r))
                    .collect(),
            );
        }
    }
    let decl = prepare(w, pos)?;
    let mut refs = vec![];
    if p.context.include_declaration {
        refs.push(Location::new(decl.uri.clone(), decl.selection_range))
    }
    for call in incoming(w, decl) {
        for range in call.from_ranges {
            refs.push(Location::new(call.from.uri.clone(), range))
        }
    }
    Some(refs)
}
