//! Shared Bluespec analysis for the standalone and unified One HDL servers.
mod builtins;
use builtins::{keyword_docs, KEYWORDS, TYPES};
use hdl_core::{Analysis, Document, Source, Workspace};
use lsp_types::{
    CompletionItem, CompletionItemKind, DocumentSymbol, Location, Position, Range, SymbolKind, Url,
};
use tree_sitter::Node;

#[derive(Default)]
pub struct Bsv {
    pub design: design::Design,
}

impl Analysis for Bsv {
    const DIALECT: &'static str = "BSV";
    const SOURCE: &'static str = "bsv-lsp";
    fn language() -> tree_sitter::Language {
        tree_sitter_bsv::LANGUAGE.into()
    }
    fn visit(&mut self, src: &Source, n: Node<'_>, symbols: &mut Vec<DocumentSymbol>) {
        self.design.visit(src, n);
        let kind = symbol_kind(n.kind());
        if kind != SymbolKind::NULL {
            if let Some(name) = decl_name(n) {
                symbols.push(src.symbol(n, name, kind));
            }
        }
    }
}

fn decl_name(node: Node<'_>) -> Option<Node<'_>> {
    if let Some(name) = node.child_by_field_name("name") {
        return Some(name);
    }
    let mut cursor = node.walk();
    let found = node
        .named_children(&mut cursor)
        .find(|child| child.kind() == "identifier");
    found
}

fn symbol_kind(kind: &str) -> SymbolKind {
    match kind {
        "package_declaration" => SymbolKind::PACKAGE,
        "module_declaration" => SymbolKind::MODULE,
        "interface_declaration" => SymbolKind::INTERFACE,
        "typeclass_declaration" | "typeclass_instance_declaration" => SymbolKind::CLASS,
        "typedef_declaration" => SymbolKind::TYPE_PARAMETER,
        "function_declaration" | "method_declaration" => SymbolKind::FUNCTION,
        "rule_declaration" => SymbolKind::EVENT,
        "var_declaration" => SymbolKind::VARIABLE,
        _ => SymbolKind::NULL,
    }
}

/// Completion candidates for the current set of open BSV documents.
pub fn completions(workspace: &Workspace<Bsv>) -> Vec<CompletionItem> {
    let item = |label: &str, kind, detail: &str| CompletionItem {
        label: label.to_owned(),
        kind: Some(kind),
        detail: Some(detail.to_owned()),
        ..Default::default()
    };
    KEYWORDS
        .iter()
        .map(|word| item(word, CompletionItemKind::KEYWORD, "BSV keyword"))
        .chain(
            TYPES
                .iter()
                .map(|ty| item(ty, CompletionItemKind::TYPE_PARAMETER, "BSV built-in type")),
        )
        .chain(
            workspace
                .names
                .keys()
                .map(|name| item(name, CompletionItemKind::MODULE, "BSV declaration")),
        )
        .collect()
}

/// Return documentation and the UTF-16 token range in this snapshot.
pub fn documentation(doc: &Document<Bsv>, position: Position) -> Option<(Range, String)> {
    let (node, word) = doc.source().token(position)?;
    let text = keyword_docs(word)
        .map(str::to_owned)
        .or_else(|| match node.kind() {
            "identifier" => Some(format!("BSV identifier: {word}")),
            "type_identifier" | "type_name" => Some(format!("BSV type: {word}")),
            _ => None,
        })?;
    Some((doc.source().range(node), text))
}

/// Resolve names using the same workspace snapshot as the source token.
pub fn definition(workspace: &Workspace<Bsv>, uri: &Url, position: Position) -> Option<Location> {
    let (_, word) = workspace.docs.get(uri)?.source().token(position)?;
    workspace.definition(uri, word)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lsp_types::TextDocumentContentChangeEvent;
    type Document = hdl_core::Document<Bsv>;
    type Workspace = hdl_core::Workspace<Bsv>;

    #[test]
    fn shared_queries_follow_open_documents() {
        let mut workspace = Workspace::default();
        let api = Url::parse("file:///Api.bsv").unwrap();
        let caller = Url::parse("file:///Client.bsv").unwrap();
        let source = "package Client; import Api::*; endpackage";
        let (client, errors) = Document::parse(source.into(), 1).unwrap();
        assert!(errors.is_empty(), "{errors:?}");
        let pos = Position::new(0, source.find("Api").unwrap() as u32);
        let (span, docs) = documentation(&client, Position::new(0, 1)).unwrap();
        assert_eq!(span, Range::new(Position::new(0, 0), Position::new(0, 7)));
        assert!(docs.contains("BSV package"));
        workspace.insert(caller.clone(), client);
        let (declaration, _) = Document::parse("package Api; endpackage".into(), 1).unwrap();
        workspace.insert(api.clone(), declaration);
        assert_eq!(definition(&workspace, &caller, pos).unwrap().uri, api);
        assert!(completions(&workspace)
            .iter()
            .any(|item| item.label == "Api"));
        workspace.remove(&api);
        assert!(definition(&workspace, &caller, pos).is_none());
        assert!(!completions(&workspace)
            .iter()
            .any(|item| item.label == "Api"));
    }

    #[test]
    fn unicode_positions() {
        let text = "/*中🚀*/ package Foo;\r\nendpackage";
        let (d, errors) = Document::parse(text.into(), 1).unwrap();
        assert!(errors.is_empty());
        let p = Position::new(0, 16);
        assert_eq!(d.source().token(p).unwrap().1, "Foo");
        assert_eq!(d.symbols[0].selection_range.start, p);
        assert!(d.source().token(Position::new(0, 4)).is_none());
        assert!(d.source().token(Position::new(2, 0)).is_none());
    }
    #[test]
    fn local_first_and_invalidation() {
        let mut w = Workspace::default();
        let a = Url::parse("file:///a.bsv").unwrap();
        let b = Url::parse("file:///b.bsv").unwrap();
        for uri in [&a, &b] {
            w.insert(
                uri.clone(),
                Document::parse("package A; endpackage".into(), 1)
                    .unwrap()
                    .0,
            );
        }
        assert_eq!(w.definition(&b, "A").unwrap().uri, b);
        w.insert(
            b.clone(),
            Document::parse("package B; endpackage".into(), 2)
                .unwrap()
                .0,
        );
        assert_eq!(w.definition(&b, "A").unwrap().uri, a);
        w.remove(&a);
        assert!(w.definition(&b, "A").is_none());
    }

    #[test]
    fn incremental_matches_full() {
        let (doc, _) = Document::parse("package A;\r\nendpackage".into(), 1).unwrap();
        let edit = |line, a, b, text: &str| TextDocumentContentChangeEvent {
            range: Some(Range::new(Position::new(line, a), Position::new(line, b))),
            range_length: None,
            text: text.into(),
        };
        let (updated, diags) = doc
            .change(vec![edit(0, 0, 0, "// 中🚀\n"), edit(1, 8, 9, "New")], 2)
            .unwrap();
        let (fresh, expected) =
            Document::parse("// 中🚀\npackage New;\r\nendpackage".into(), 2).unwrap();
        assert_eq!(updated.source().text(), fresh.source().text());
        assert_eq!(updated.symbols, fresh.symbols);
        assert_eq!(diags, expected);
        assert!(updated.change(vec![edit(0, 0, 1, "")], 1).is_none());
        assert!(updated.change(vec![edit(0, 5, 5, "")], 3).is_none());
        let (bad, errors) = updated.change(vec![edit(2, 0, 10, "")], 3).unwrap();
        assert!(!errors.is_empty());
        assert_eq!(
            bad.change(vec![edit(2, 0, 0, "endpackage")], 4)
                .unwrap()
                .0
                .symbols,
            fresh.symbols
        );
    }
}

pub mod design;
pub mod rtl;
