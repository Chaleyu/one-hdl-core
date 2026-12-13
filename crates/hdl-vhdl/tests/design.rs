use hdl_core::{Document, Workspace};
use hdl_vhdl::{navigation::Index, Vhdl};
use lsp_types::*;

fn parse(s: &str) -> Document<Vhdl> {
    let (d, diags) = Document::parse(s.into(), 0).unwrap();
    assert!(diags.is_empty(), "{diags:?}");
    d
}

#[test]
fn counter_interfaces_and_maps() {
    let counter = parse(include_str!("../../../fixtures/vhdl/counter.vhd"));
    let entity = &counter.analysis.entities[0];
    assert_eq!(entity.generics[0].name, "WIDTH");
    assert_eq!(entity.generics[0].default_expression.as_deref(), Some("8"));
    assert_eq!(
        entity.ports.iter().map(|f| &*f.name).collect::<Vec<_>>(),
        ["clk", "rst_n", "count"]
    );
    assert_eq!(entity.ports[2].data_type, "unsigned(WIDTH - 1 downto 0)");
    assert_eq!(counter.symbols[0].children.as_ref().unwrap().len(), 4);
    let top = parse(include_str!("../../../fixtures/vhdl/top.vhdl"));
    let i = &top.analysis.architectures[0].instances[0];
    assert_eq!(i.name, "u_counter");
    assert_eq!(i.architecture.as_deref(), Some("rtl"));
    assert_eq!(i.generic_map[0].name, "width");
    assert_eq!(i.port_map.len(), 3);
}

#[test]
fn groups_modes_and_defaults() {
    let src = "ENTITY E IS generic (constant A, B : natural range 1 to 10 := 2 + 3);
    port(i : bit; signal Q : OUT bit := '1'; Z : inout bit); end entity;";
    let d = parse(src);
    let e = &d.analysis.entities[0];
    assert_eq!(e.generics.len(), 2);
    assert_eq!(e.generics[1].data_type, "natural range 1 to 10");
    assert_eq!(e.generics[0].default_expression.as_deref(), Some("2 + 3"));
    assert_ne!(e.generics[0].selection, e.generics[1].selection);
    assert_eq!(e.ports[0].mode.as_deref(), Some("in"));
    assert_eq!(e.ports[1].mode.as_deref(), Some("out"));
    assert_eq!(e.ports[1].default_expression.as_deref(), Some("'1'"));
    assert_eq!(e.ports[2].mode.as_deref(), Some("inout"));
}

#[test]
fn extended_identifiers_and_binding_boundaries() {
    let uri = Url::parse("file:///a.vhd").unwrap();
    let mut w = Workspace::default();
    w.insert(
        uri.clone(),
        parse(
            r"entity \Mixed\ is end;
    entity Foo is end;
    architecture rtl of foo is
      component Foo is end component;
    begin
      a : entity work.\Mixed\;
      b : entity work.\mixed\;
      c : entity other.foo;
      d : component Foo;
      e : entity FOO(RTL);
    end;",
        ),
    );
    let idx = Index::new(&w, &uri);
    let is = &w.docs[&uri].analysis.architectures[0].instances;
    assert_eq!(is.len(), 4);
    assert!(idx.instance_definition(&is[0]).is_some());
    assert!(idx.instance_definition(&is[1]).is_none());
    assert!(idx.instance_definition(&is[2]).is_none());
    assert_eq!(idx.architecture_candidates(&is[3]).len(), 1);
}

#[test]
fn unnamed_architecture_selection_is_not_a_binding() {
    let mut w = Workspace::default();
    let uri = Url::parse("file:///x.vhdl").unwrap();
    w.insert(
        uri.clone(),
        parse(
            "entity E is end;
      architecture rtl of E is begin end;
      architecture other of e is begin
        u : entity work.e;
        v : entity work.e(Rtl);
      end;",
        ),
    );
    let idx = Index::new(&w, &uri);
    let arch = &w.docs[&uri].analysis.architectures;
    let instances = &arch[1].instances;
    assert_eq!(idx.architecture_candidates(&instances[0]).len(), 2);
    assert_eq!(
        idx.architecture_candidates(&instances[1])[0].range,
        arch[0].selection
    );
    w.insert(
        Url::parse("file:///duplicate.vhd").unwrap(),
        parse("entity e is end;"),
    );
    assert!(Index::new(&w, &uri).entity_definition("E").is_none());
}

#[test]
fn utf16_incremental_change_matches_fresh_parse() {
    let src = "-- 🚀\r\nentity \\A🚀\\ is port (d: in bit); end;";
    let (d, _) = Document::<Vhdl>::parse(src.into(), 1).unwrap();
    let old = &d.analysis.entities[0];
    assert_eq!(old.selection.end, Position::new(1, 12));
    let (edited, diags) = d
        .change(
            vec![TextDocumentContentChangeEvent {
                range: Some(old.ports[0].selection),
                range_length: None,
                text: "data".into(),
            }],
            2,
        )
        .unwrap();
    assert!(diags.is_empty());
    let cold = parse(&src.replace("(d:", "(data:"));
    assert_eq!(edited.symbols, cold.symbols);
    assert_eq!(edited.analysis.entities[0].ports[0].name, "data");
}

#[test]
fn qualified_architecture_names_in_generate_blocks() {
    let uri = Url::parse("file:///qualified.vhdl").unwrap();
    let mut w = Workspace::default();
    w.insert(
        uri.clone(),
        parse(
            "entity Child is end;
    architecture rtl of WORK.Child is begin
      g: for i in 0 to 1 generate
        u: entity work.CHILD(rtl);
      end generate;
    end;
    architecture rtl of vendor.Child is begin end;",
        ),
    );
    let idx = Index::new(&w, &uri);
    let doc = &w.docs[&uri].analysis;
    let rtl = &doc.architectures[0];
    assert_eq!(rtl.library.as_deref(), Some("WORK"));
    assert_eq!(rtl.entity, "Child");
    let locs = idx.architecture_candidates(&rtl.instances[0]);
    assert_eq!(locs, [Location::new(uri.clone(), rtl.selection)]);
    let goto = |a: usize| {
        idx.definition(&TextDocumentPositionParams {
            text_document: TextDocumentIdentifier { uri: uri.clone() },
            position: doc.architectures[a].entity_range.start,
        })
    };
    assert_eq!(goto(0).unwrap().range, doc.entities[0].selection);
    assert!(goto(1).is_none());
}
