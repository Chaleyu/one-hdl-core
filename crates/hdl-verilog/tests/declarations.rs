use hdl_core::Document;
use hdl_verilog::{Module, ParameterStyle, Verilog};

fn parse(text: &str) -> Module {
    let (doc, diagnostics) = Document::<Verilog>::parse(text.to_owned(), 1).unwrap();
    assert!(diagnostics.is_empty(), "{text}: {diagnostics:?}");
    doc.analysis.modules.into_iter().next().unwrap()
}

#[test]
fn ansi_and_inherited_dimensions() {
    let m = parse(
        "module bus #(parameter int W=8, X=2, parameter Y=W+1, parameter type T=logic[3:0])
        (input logic signed [1:0][W-1:0] a [3:0], b [4], output T c);
         localparam Z=42; if(1) begin :g localparam N=0; end endmodule",
    );
    assert_eq!(m.parameters, ["W", "X", "Y", "T"]);
    assert_eq!(m.parameter_details[1].data_type.as_deref(), Some("int"));
    assert_eq!(
        m.parameter_details[2].default_expression.as_deref(),
        Some("W+1")
    );
    assert_eq!(m.parameter_details[3].kind, "type");
    assert_eq!(
        m.parameter_details[3].default_expression.as_deref(),
        Some("logic[3:0]")
    );
    let b = &m.port_details[1];
    assert_eq!(b.direction.as_deref(), Some("input"));
    assert_eq!(b.data_type.as_deref(), Some("logic signed"));
    assert_eq!(b.packed_dimensions, ["[1:0]", "[W-1:0]"]);
    assert_eq!(b.unpacked_dimensions, ["[4]"]);
    assert_eq!(m.port_details[0].unpacked_dimensions, ["[3:0]"]);
    assert!(m.port_details[2].packed_dimensions.is_empty());
    let preview = m.instance_preview(ParameterStyle::LiteralDefaults);
    assert_eq!(preview.warnings.len(), 2);
    assert!(preview.text.contains(".W(8)") && preview.text.contains(".X(2)"));
    assert!(!preview.text.contains(".Y(") && !preview.text.contains(".T("));
    let instance = parse(&format!("module parent; {} endmodule", preview.text));
    assert_eq!(instance.instances[0].connected, m.ports);
    let tb = m.testbench(ParameterStyle::SameName);
    assert!(tb.text.contains("typedef logic[3:0] T;"));
    assert_eq!(parse(&tb.text).instances[0].connected, m.ports);
}

#[test]
fn non_ansi_ports_keep_header_order_and_body_source() {
    let m = parse("module legacy(b,a,c);\r\n input wire [7:0] a,b;\r\n output reg c; endmodule");
    assert_eq!(m.ports, ["b", "a", "c"]);
    assert_eq!(m.port_details[0].header_name.start.line, 0);
    assert_eq!(m.port_details[0].selection.start.line, 1);
    assert_eq!(m.port_details[0].description(), "input wire [7:0] b");
    assert_eq!(m.port_details[2].description(), "output reg c");
    assert!(m
        .testbench(ParameterStyle::SameName)
        .text
        .contains("logic [7:0] b;"));
}

#[test]
fn literal_overrides_and_required_parameters() {
    let m = parse(
        "module m #(parameter int W, parameter B=8'hff, parameter C=W*2) (input a); endmodule",
    );
    let result = m.instance_preview(ParameterStyle::LiteralDefaults);
    assert!(result.text.contains(".W(W)") && result.text.contains(".B(8'hff)"));
    assert!(!result.text.contains(".C("));
    assert_eq!(result.warnings.len(), 2);
    let tb = m.testbench(ParameterStyle::SameName);
    assert_eq!(tb.warnings.len(), 1);
    assert!(tb.text.contains("TODO: define W"));
}

#[test]
fn interface_and_unknown_port_type() {
    let link = parse("interface link_if #(parameter W=4)(input clk); endinterface");
    assert_eq!(link.parameters, ["W"]);
    assert_eq!(link.ports, ["clk"]);
    let m = parse("module m(input clk, link_if.master bus); endmodule");
    let preview = m.testbench(ParameterStyle::SameName);
    assert!(preview.warnings.iter().any(|s| s.contains("bus")));
    assert!(preview.text.contains("TODO: declare bus"));
}
