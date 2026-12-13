use tree_sitter::{Parser, Query};

#[test]
fn highlights_compile() {
    Query::new(
        &tree_sitter_bsv::LANGUAGE.into(),
        include_str!("../queries/highlights.scm"),
    )
    .unwrap();
}

#[test]
fn parser_corpus() {
    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_bsv::LANGUAGE.into())
        .unwrap();
    for (source, errors) in [
        (include_str!("../examples/counter.bsv"), false),
        (
            include_str!("../../../fixtures/mixed/rtl/Wrapper.bsv"),
            false,
        ),
        (
            "import \"BVI\" leaf = module mkLeaf(Empty); default_clock ; endmodule",
            true,
        ),
        ("package A; // 中文\nendpackage", false),
        (
            "package A; interface X; method Action y(); endinterface endpackage",
            false,
        ),
        ("package Bad; module bad(); if ( endpackage", true),
        ("package A;", true),
    ] {
        let tree = parser.parse(source, None).unwrap();
        assert_eq!(
            tree.root_node().has_error(),
            errors,
            "{source}: {}",
            tree.root_node().to_sexp()
        );
    }
}
