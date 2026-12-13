use hdl_core::{Document, Workspace};
use hdl_tcl::{navigation, Tcl};
use lsp_types::*;

fn parse(text: &str) -> Document<Tcl> {
    let (doc, errors) = Document::parse(text.into(), 1).unwrap();
    assert!(errors.is_empty(), "{text} {errors:?}");
    doc
}

#[test]
fn procedure_and_braced_data_are_distinct() {
    let doc = parse(include_str!("../../../fixtures/tcl/helpers.tcl"));
    let proc = &doc.analysis.procedures[0];
    assert_eq!(proc.parameters, ["path", "top"]);
    assert_eq!(doc.symbols[0].name, "add_design");
    assert!(doc
        .analysis
        .commands
        .iter()
        .all(|c| c.in_procedure && c.dynamic));
    let data=parse("# proc fake {} {}\nputs {proc fake {} {}}\nset x {set_property PACKAGE_PIN A1 [get_ports clk]}\nproc run {} {create_clock -period 10 [get_ports clk]}");
    assert_eq!(data.analysis.procedures.len(), 1);
    assert!(data.analysis.constraints.is_empty());
}

#[test]
fn board_clock_dictionary_and_bus_bit() {
    let doc = parse(include_str!("../../../fixtures/tcl/pins.xdc"));
    let f = &doc.analysis.constraints;
    assert_eq!(f.len(), 4);
    assert_eq!(f[0].clock_name.as_deref(), Some("sys_clk"));
    assert_eq!(f[0].period_ns.as_deref(), Some("10.000"));
    assert_eq!(f[3].port, "led[0]");
    assert_eq!(f[3].package_pin.as_deref(), Some("H5"));
    assert_eq!(f[3].iostandard.as_deref(), Some("LVCMOS33"));
    assert_eq!(f[3].port_range.start.line, 4);
}

#[test]
fn dynamic_and_ambiguous_constraints_are_not_facts() {
    for statement in [
        "set_property PACKAGE_PIN $pin [get_ports clk]",
        "set_property PACKAGE_PIN E3 [get_ports $name]",
        "set_property PACKAGE_PIN E3 [get_ports {a b}]",
        "set_property PACKAGE_PIN E3 [get_ports data[0]]",
        "set_property PACKAGE_PIN E3 [get_ports {data[*]}]",
        "set_property PACKAGE_PIN E3 [get_ports *]",
        "set_property PACKAGE_PIN E3 [get_ports foo; get_ports bar]",
        "set_property PACKAGE_PIN E3 [get_ports -filter name]",
        "set_property PACKAGE_PIN E3 [get_ports$fn clk]",
        "set_property -dict {PACKAGE_PIN A1 PACKAGE_PIN A2} [get_ports clk]",
        "set_property -dict {PACKAGE_PIN A1 IOSTANDARD} [get_ports clk]",
        "create_clock -period $p [get_ports clk]",
        "create_clock -period NaN [get_ports clk]",
        "create_clock -period -3 [get_ports clk]",
        "create_clock -period 2 -period 5 [get_ports clk]",
    ] {
        let (doc, _) = Document::<Tcl>::parse(statement.into(), 1).unwrap();
        assert!(doc.analysis.constraints.is_empty(), "{statement}");
        assert!(
            doc.source().has_errors()
                || doc
                    .analysis
                    .commands
                    .iter()
                    .any(|c| c.dynamic || c.unresolved.is_some()),
            "{statement}"
        );
    }
}

#[test]
fn ordered_statements_continuations_and_incremental_utf16() {
    let s="puts \"🚀\"; set_property PACKAGE_PIN A1 \\\r\n  [get_ports {clk}]; set_property PACKAGE_PIN B2 [get_ports clk]\r\n";
    let d = parse(s);
    assert_eq!(d.analysis.constraints.len(), 2);
    assert_eq!(d.analysis.constraints[0].range.start, Position::new(0, 11));
    let (updated, diagnostics) = d
        .change(
            vec![TextDocumentContentChangeEvent {
                range: Some(d.analysis.commands[1].arguments[1].range),
                range_length: None,
                text: "C3".into(),
            }],
            2,
        )
        .unwrap();
    assert!(diagnostics.is_empty());
    assert_eq!(
        updated.analysis.constraints[0].package_pin.as_deref(),
        Some("C3")
    );
    assert_eq!(
        updated.analysis.constraints[1].package_pin.as_deref(),
        Some("B2")
    );
    assert_eq!(updated.symbols, parse(&s.replace("A1", "C3")).symbols);
}

fn completions(prefix: &str, ext: &str) -> Vec<String> {
    let uri = Url::parse(&format!("file:///test.{ext}")).unwrap();
    let mut w = Workspace::default();
    w.insert(
        uri.clone(),
        Document::parse(prefix.to_owned(), 1).unwrap().0,
    );
    let pos = Position::new(
        prefix.lines().count().saturating_sub(1) as u32,
        prefix
            .lines()
            .last()
            .unwrap_or_default()
            .encode_utf16()
            .count() as u32,
    );
    navigation::completion(
        &w,
        &TextDocumentPositionParams {
            text_document: TextDocumentIdentifier { uri },
            position: pos,
        },
    )
    .unwrap_or_default()
    .into_iter()
    .map(|item| item.label)
    .collect()
}

#[test]
fn nested_command_and_flag_completion() {
    assert_eq!(
        completions("create_clock -period 5 [get_por", "xdc"),
        ["get_ports"]
    );
    assert_eq!(completions("set_property PAC", "xdc"), ["PACKAGE_PIN"]);
    assert_eq!(completions("create_clock -p", "xdc"), ["-period"]);
    let flags = completions("create_clock -period 5 \\\r\n  -", "xdc");
    assert!(!flags.iter().any(|f| f == "-period"));
    assert!(flags.iter().any(|f| f == "-name"));
    assert_eq!(completions("puts a; read_verilog -s", "tcl"), ["-sv"]);
    assert_eq!(completions("synth_de", "tcl"), ["synth_design"]);
    assert!(completions("read_ver", "xdc").is_empty());
    assert!(completions("# create_clock -p", "xdc").is_empty());
    assert!(completions("puts \"[get_ports clk] read_ver", "tcl").is_empty());
    assert!(completions("puts {read_ver", "tcl").is_empty());
    for (ext, count) in [("tcl", 731), ("xdc", 105)] {
        let mut items = completions("", ext);
        assert_eq!(items.len(), count);
        items.sort();
        items.dedup();
        assert_eq!(items.len(), count);
    }
}

#[test]
fn dynamic_path_and_outside_paths_never_resolve() {
    let mut w = Workspace::default();
    // A drive-less file:///design URI cannot round-trip through a Windows Path.
    let dir = std::env::temp_dir().join("design");
    let uri = Url::from_file_path(dir.join("build.tcl")).unwrap();
    let target = Url::from_file_path(dir.join("helpers.tcl")).unwrap();
    w.insert(target.clone(), parse("proc helper {} {}"));
    w.insert(uri.clone(),parse("source helpers.tcl\nsource [file join $dir helpers.tcl]\nsource ../design/helpers.tcl\nsource /design/helpers.tcl\nsource $script\n"));
    let targets = w.docs[&uri]
        .analysis
        .commands
        .iter()
        .filter_map(|c| navigation::script_target(&w, &uri, c))
        .collect::<Vec<_>>();
    assert_eq!(targets, [Location::new(target, Range::default())]);
}

#[test]
fn dynamic_names_are_not_static_declarations() {
    let doc = parse("proc helper$name {} {}\nset_property$mode PACKAGE_PIN E3 [get_ports clk]");
    assert!(doc.analysis.procedures.is_empty());
    assert!(doc.analysis.constraints.is_empty());
}

#[test]
fn catch_with_result_and_options_is_valid() {
    for text in [
        "set code [catch {run} message options]",
        "catch {run} message options\n",
        "proc test {} {if {[catch {run} message options]} {puts $message}}",
    ] {
        let d = parse(text);
        assert!(!d.source().has_errors());
        if text.starts_with("proc") {
            assert_eq!(d.analysis.procedures[0].name, "test");
        }
    }
    let (bad, errors) =
        Document::<Tcl>::parse("set code [catch {run} message options\n".into(), 1).unwrap();
    assert!(bad.source().has_errors() && !errors.is_empty());
}
