use hdl_core::Document;
use hdl_scala::{Component, Dialect, Member, Scala};
use lsp_types::{Position, Range, TextDocumentContentChangeEvent};

const COUNTER: &str = include_str!("../../../fixtures/spinalhdl/Counter.scala");
fn parse(s: &str) -> Document<Scala> {
    let (doc, errors) = Document::parse(s.to_owned(), 1).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    doc
}
fn member<'a>(c: &'a Component, name: &str) -> &'a Member {
    c.members
        .iter()
        .find(|m| m.name == name)
        .unwrap_or_else(|| panic!("missing {name}"))
}

#[test]
fn two_dialects_share_one_structural_model() {
    let chisel = parse(include_str!("../../../fixtures/chisel/Counter.scala"));
    let spinal = parse(COUNTER);
    let a = &chisel.analysis.components[0];
    let b = &spinal.analysis.components[0];
    assert_eq!(a.dialect, Dialect::Chisel);
    assert_eq!(b.dialect, Dialect::SpinalHdl);
    assert_eq!(a.members.len(), b.members.len());
    for (x, y) in a.members.iter().zip(&b.members) {
        assert_eq!(
            (x.kind, &x.name, x.direction),
            (y.kind, &y.name, y.direction)
        );
    }
    assert_eq!(member(a, "io.count").width, member(b, "io.count").width);
    assert_eq!(member(b, "io.count").width.as_deref(), Some("width"));
    assert_eq!(
        member(b, "count").expression,
        "Reg(UInt(width bits)) init(0)"
    );
    assert_eq!(
        b.statements
            .iter()
            .map(|s| s.operator.as_str())
            .collect::<Vec<_>>(),
        ["when", ":=", ":="]
    );
    assert_eq!(
        spinal.symbols[0].detail.as_deref(),
        Some("SpinalHDL Component")
    );
}

#[test]
fn ports_streams_domains_memory_and_states() {
    let src = r#"import spinal.core._
import spinal.lib._
import spinal.lib.fsm._
class Packet extends Bundle {
  val data = Bits(12 bits)
}
class Engine extends Component {
  val io = new Bundle {
    val enable, ready = in Bool()
    val result = out port Bits(12 bits)
    val serial = inout(Analog(Bool()))
    val tx = master Stream(UInt(8 bits))
    val rx = slave(Flow(UInt(8 bits)))
  }
  val domain = ClockDomain(clock = io.enable)
  val slow = new ClockingArea(domain) {
    val value = RegNextWhen(io.ready, io.enable)
    val stage = new Area { val delay = RegNext(value) }
  }
  val fsm = new StateMachine {
    val idle = new State with EntryPoint
    val active = new State
  }
  val mem = Mem(Bits(12 bits),16)
  val pipe = Stream(UInt(8 bits))
  io.tx << pipe
  io.result := mem(0) << 2
}"#;
    let d = parse(src);
    let b = &d.analysis.components[0];
    assert_eq!(b.kind, "bundle");
    assert_eq!(member(b, "data").width.as_deref(), Some("12"));
    let m = &d.analysis.components[1];
    for (name, kind) in [
        ("domain", "clockDomain"),
        ("slow", "clockingArea"),
        ("slow.value", "register"),
        ("slow.stage", "area"),
        ("slow.stage.delay", "register"),
        ("fsm", "stateMachine"),
        ("fsm.idle", "state"),
        ("fsm.active", "state"),
        ("mem", "memory"),
        ("pipe", "channel"),
    ] {
        assert_eq!(member(m, name).kind, kind, "{name}");
    }
    for (port, dir, ty) in [
        ("io.enable", "input", "Bool()"),
        ("io.ready", "input", "Bool()"),
        ("io.result", "output", "Bits(12 bits)"),
        ("io.serial", "inout", "Analog(Bool())"),
        ("io.tx", "master", "Stream(UInt(8 bits))"),
        ("io.rx", "slave", "Flow(UInt(8 bits))"),
    ] {
        let f = member(m, port);
        assert_eq!(f.direction, Some(dir));
        assert_eq!(f.data_type.as_deref(), Some(ty));
    }
    assert_eq!(m.statements.len(), 2);
    assert_eq!(m.statements[0].operator, "<<");
    assert_eq!(m.statements[1].operator, ":=");
}

#[test]
fn scala_three_incremental_edit_and_qualified_base() {
    let text = "/* 🚀 */ class Device extends spinal.core.BlackBox:\r\n  val pin = in(Bool())\r\n";
    let doc = parse(text);
    let component = &doc.analysis.components[0];
    assert_eq!(component.selection.start, Position::new(0, 15));
    let change = TextDocumentContentChangeEvent {
        range: Some(Range::new(Position::new(1, 12), Position::new(1, 14))),
        range_length: None,
        text: "out".into(),
    };
    let (edited, errors) = doc.change(vec![change], 2).unwrap();
    assert!(errors.is_empty());
    assert_eq!(edited.symbols, parse(&text.replace("in(", "out(")).symbols);
    assert_eq!(
        member(&edited.analysis.components[0], "pin").direction,
        Some("output")
    );
    assert_eq!(member(component, "pin").direction, Some("input"));
}

#[test]
fn ambiguous_or_unrelated_scala_is_not_hardware() {
    for s in [
        "class A extends Component {}",
        "import spinal.core._\nclass B extends pkg.Component {}",
        "import chisel3._\nimport spinal.core._\nclass C extends Bundle {}",
        "import spinal.core.Bool\nclass D extends Module {}",
        "import chisel3._\nclass E extends Component {}",
    ] {
        assert!(parse(s).symbols.is_empty(), "{s}");
    }
    let d = parse(
        r#"import spinal.core.{Bundle,Component}
case class Bus() extends Bundle {}
class Device extends Component { val io = Bus() }"#,
    );
    assert_eq!(d.analysis.components.len(), 2);
    assert_eq!(
        member(&d.analysis.components[1], "io").target.as_deref(),
        Some("Bus")
    );
}

#[test]
fn local_imports_do_not_change_other_scala_objects() {
    let doc = parse(
        r#"object A {
  import chisel3._
  class First extends Bundle {}
}
object B {
  import spinal.core.*
  class Second extends Bundle {}
}
class Plain extends Bundle {}"#,
    );
    let components = &doc.analysis.components;
    assert_eq!(components.len(), 2);
    assert_eq!(components[0].dialect, Dialect::Chisel);
    assert_eq!(components[1].dialect, Dialect::SpinalHdl);
    assert!(doc.analysis.imports.is_empty());
}
