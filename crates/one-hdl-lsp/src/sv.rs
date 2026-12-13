use hdl_core::{Document, Workspace};
use hdl_verilog::{contains, Module, Verilog};
use tower_lsp::lsp_types::*;

type Index = Workspace<Verilog>;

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
    w.definition(&p.text_document.uri, target(w, p)?.0)
}

pub fn hover(w: &Index, p: &TextDocumentPositionParams) -> Option<Hover> {
    let (name, range) = target(w, p)?;
    let (_, m) = resolve(w, &p.text_document.uri, name)?;
    Some(Hover {
        range: Some(range),
        contents: HoverContents::Scalar(MarkedString::LanguageString(LanguageString {
            language: "systemverilog".into(),
            value: m.instantiate(),
        })),
    })
}

pub fn completion(w: &Index, p: &TextDocumentPositionParams) -> Option<Vec<CompletionItem>> {
    let uri = &p.text_document.uri;
    let doc = w.docs.get(uri)?;
    for m in &doc.analysis.modules {
        for i in &m.instances {
            if contains(i.range, p.position) {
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
                    decl.ports
                        .iter()
                        .filter(|port| !i.connected.contains(port))
                        .map(|port| CompletionItem {
                            label: port.clone(),
                            kind: Some(CompletionItemKind::FIELD),
                            detail: Some(format!("{} port", decl.name)),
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

pub fn connect_ports(w: &Index, p: CodeActionParams) -> Option<CodeAction> {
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
    let range = i.empty?;
    let (_, decl) = resolve(w, &uri, &i.target)?;
    if decl.ports.is_empty() {
        return None;
    }
    let line = doc.source().line_prefix(range.start)?;
    let indent = &line[..line.len() - line.trim_start().len()];
    let new_text = format!("\n{indent}    {}\n{indent}", decl.connections(indent));
    Some(CodeAction {
        title: format!("Connect ports of {}", i.name),
        kind: Some(CodeActionKind::REFACTOR_REWRITE),
        edit: Some(WorkspaceEdit {
            changes: Some([(uri, vec![TextEdit { range, new_text }])].into()),
            ..Default::default()
        }),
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
    let decl = prepare(w, &p.text_document_position)?;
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
