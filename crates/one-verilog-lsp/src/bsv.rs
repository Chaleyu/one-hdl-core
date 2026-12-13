use hdl_core::{Analysis, Source};
use tower_lsp::lsp_types::*;
use tree_sitter::Node;
#[derive(Default)]
pub struct Bsv;

impl Analysis for Bsv {
    const DIALECT: &'static str = "BSV";
    const SOURCE: &'static str = "bsv-lsp";
    fn language() -> tree_sitter::Language {
        tree_sitter_bsv::LANGUAGE.into()
    }
    fn visit(&mut self, src: &Source, n: Node<'_>, symbols: &mut Vec<DocumentSymbol>) {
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

#[cfg(test)]
mod tests {
    use super::*;
    type Document = hdl_core::Document<Bsv>;
    type Workspace = hdl_core::Workspace<Bsv>;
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
