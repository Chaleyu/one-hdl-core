use hdl_core::Document;
use hdl_scala::Scala;
use lsp_types::{Position, Range, TextDocumentContentChangeEvent};
const COUNTER: &str = include_str!("../../../fixtures/chisel/Counter.scala");
const TOP: &str = include_str!("../../../fixtures/chisel/Top.scala");

fn parse(src: &str) -> Document<Scala> {
    let (doc, errors) = Document::parse(src.into(), 1).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    doc
}

#[test]
fn scala_two_chisel_hardware_only() {
    let d = parse(COUNTER);
    assert_eq!(d.symbols.len(), 1);
    let m = &d.analysis.components[0];
    assert_eq!(m.name, "Counter");
    let fields: Vec<_> = m
        .members
        .iter()
        .map(|f| (f.kind, f.name.as_str()))
        .collect();
    assert_eq!(
        fields,
        [
            ("parameter", "width"),
            ("io", "io"),
            ("port", "io.enable"),
            ("port", "io.count"),
            ("register", "count")
        ]
    );
    assert_eq!(m.members[0].expression, "8");
    assert_eq!(m.members[2].direction, Some("input"));
    assert_eq!(m.members[3].width.as_deref(), Some("width"));
    assert_eq!(m.members[3].data_type.as_deref(), Some("UInt(width.W)"));
    assert_eq!(
        m.statements
            .iter()
            .map(|s| s.operator.as_str())
            .collect::<Vec<_>>(),
        ["when", ":=", ":="]
    );
    assert_eq!(m.statements[2].left, "io.count");
}

#[test]
fn scala_three_instances_and_ports() {
    let d = parse(TOP);
    let m = &d.analysis.components[0];
    assert_eq!(m.members[0].target.as_deref(), Some("Counter"));
    assert_eq!(m.members[1].name, "another");
    assert_eq!(m.members[2].data_type.as_deref(), Some("UInt(8.W)"));
    assert_eq!(m.members[2].direction, Some("output"));
}

#[test]
fn named_bundle_wires_and_qualified_base() {
    let d=parse("package demo\nimport chisel3._\nclass Bus extends Bundle { val data = Input(UInt(16.W)) }\nclass Device extends RawModule { val io = IO(new Bus); val w = WireDefault(0.U); val r = RegNext(w) }");
    assert_eq!(d.analysis.package, "demo");
    assert_eq!(d.analysis.components[0].kind, "bundle");
    let fields = &d.analysis.components[1].members;
    assert_eq!(fields[0].target.as_deref(), Some("Bus"));
    assert_eq!(fields[1].kind, "wire");
    assert_eq!(fields[2].kind, "register");
    assert_eq!(parse("class C extends chisel3.Module {}").symbols.len(), 1);
    assert!(parse("class C extends Module { val x = IO(1) }")
        .symbols
        .is_empty());
    assert!(parse("import chisel3._\nobject Emit extends App {}")
        .symbols
        .is_empty());
}

#[test]
fn utf16_edit_matches_cold_parse() {
    let text = "import chisel3._\r\n/*🚀*/ class A extends Module { val r = RegInit(0.U) }";
    let d = parse(text);
    let start = d.symbols[0].selection_range.start;
    assert_eq!(start, Position::new(1, 13));
    let edit = TextDocumentContentChangeEvent {
        range: Some(Range::new(start, Position::new(1, 14))),
        range_length: None,
        text: "Renamed".into(),
    };
    let (next, errors) = d.change(vec![edit], 2).unwrap();
    assert!(errors.is_empty());
    assert_eq!(
        next.symbols,
        parse(&text.replace("class A", "class Renamed")).symbols
    );
    assert_eq!(d.symbols[0].name, "A");
}

#[test]
fn imported_class_and_qualified_type_stay_in_the_right_package() {
    use hdl_core::Workspace;
    use hdl_scala::navigation::resolve;
    use lsp_types::Url;
    let mut w = Workspace::default();
    let a = Url::parse("file:///a.scala").unwrap();
    let b = Url::parse("file:///b.scala").unwrap();
    let top = Url::parse("file:///top.scala").unwrap();
    for (pkg, uri) in [("a", &a), ("b", &b)] {
        w.insert(
            uri.clone(),
            parse(&format!(
                "package {pkg}\nimport chisel3._\nclass Leaf extends Module {{}}"
            )),
        );
    }
    w.insert(top.clone(),parse("package c\nimport chisel3._\nimport a.Leaf\nclass Top extends Module { val u = Module(new b.Leaf()) }"));
    let m = &w.docs[&top].analysis.components[0];
    assert_eq!(m.members[0].target.as_deref(), Some("b.Leaf"));
    assert_eq!(resolve(&w, &top, "Leaf").unwrap().0, &a);
    assert_eq!(resolve(&w, &top, "b.Leaf").unwrap().0, &b);
    w.insert(top.clone(), parse("package c\nimport a._\nimport b._\n"));
    assert!(resolve(&w, &top, "Leaf").is_none());
}
