//! Design declarations and direct constructor bindings from the BSV tree.
use hdl_core::Source;
use lsp_types::Range;
use tree_sitter::Node;

#[derive(Default)]
pub struct Design {
    pub packages: Vec<(String, Range)>,
    pub imports: Vec<(String, Range)>,
    pub modules: Vec<Module>,
}

pub struct Module {
    pub name: String,
    pub package: Option<String>,
    pub selection: Range,
    pub range: Range,
    pub synthesized: bool,
    pub pins: Vec<(String, Range)>,
    pub foreign: Option<(String, Range)>,
    pub instances: Vec<(String, String, Range)>,
}

impl Design {
    pub(super) fn visit(&mut self, src: &Source, n: Node<'_>) {
        let ident = |node: Node<'_>| (src.slice(node).to_owned(), src.range(node));
        match n.kind() {
            "package_declaration" | "import_declaration" | "module_declaration" => {
                let Some(name) = super::decl_name(n).filter(|id| !id.is_missing()) else {
                    return;
                };
                if n.kind() == "package_declaration" {
                    self.packages.push(ident(name));
                    return;
                }
                if n.kind() == "import_declaration" {
                    self.imports.push(ident(name));
                    return;
                }
                let package = n
                    .parent()
                    .filter(|p| p.kind() == "package_declaration")
                    .and_then(super::decl_name)
                    .map(|p| src.slice(p).to_owned());
                let mut module = Module {
                    name: src.slice(name).into(),
                    package,
                    selection: src.range(name),
                    range: src.range(n),
                    synthesized: false,
                    pins: vec![],
                    foreign: None,
                    instances: vec![],
                };
                let mut cursor = n.walk();
                for child in n.named_children(&mut cursor) {
                    match child.kind() {
                        "synthesize_attribute" => module.synthesized = true,
                        "bvi_clock_declaration" => {
                            if let Some(pin) =
                                child.named_child(1).filter(|id| id.kind() == "identifier")
                            {
                                module.pins.push(ident(pin));
                            }
                        }
                        "bvi_import" => {
                            module.foreign =
                                Some(ident(child.child_by_field_name("foreign").unwrap_or(name)))
                        }
                        "var_declaration" | "let_declaration"
                            if child
                                .child_by_field_name("binding")
                                .is_some_and(|b| b.kind() == "<-") =>
                        {
                            let (Some(label), Some(value)) =
                                (super::decl_name(child), child.child_by_field_name("value"))
                            else {
                                continue;
                            };
                            let target = if value.kind() == "call_expression" {
                                value.named_child(0)
                            } else {
                                Some(value)
                            };
                            if let Some(id) = target.filter(|t| {
                                t.kind() == "identifier" && src.slice(*t).starts_with("mk")
                            }) {
                                module.instances.push((
                                    src.slice(label).into(),
                                    src.slice(id).into(),
                                    src.range(id),
                                ));
                            }
                        }
                        _ => {}
                    }
                }
                self.modules.push(module);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn packages_attributes_and_bvi() {
        let source = r#"package X; import Types::*;
        // module fake(); endmodule
        import "BVI" rtl = module mkForeign(Empty); endmodule
        (* synthesize *) module mkTop(Empty);
            let child <- mkForeign();
            let str = "module hidden(); endmodule";
        endmodule endpackage"#;
        let (doc, diagnostics) = hdl_core::Document::<crate::Bsv>::parse(source.into(), 1).unwrap();
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
        let d = doc.analysis.design;
        assert_eq!(d.modules.len(), 2);
        assert_eq!(d.modules[0].foreign.as_ref().unwrap().0, "rtl");
        assert!(d.modules[1].synthesized);
        assert_eq!(d.modules[1].instances[0].1, "mkForeign");
    }
}
