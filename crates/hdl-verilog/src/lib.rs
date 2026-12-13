//! Structural Verilog/SV analysis. No preprocessing or elaboration.
mod bindings;
mod declarations;
mod generation;
mod locals;
pub use bindings::{Binding, Connections};
pub use declarations::{Parameter, Port};
pub use generation::{ParameterStyle, Preview};
use hdl_core::{Analysis, Source};
pub use locals::Locals;
use lsp_types::{DocumentSymbol, Position, Range, SymbolKind};
use tree_sitter::Node;

#[derive(Default)]
pub struct Verilog {
    pub modules: Vec<Module>,
    /// Source-map candidates taken only from actual line-comment nodes.
    pub scala_comments: Vec<Range>,
    pub packages: Vec<(String, Range)>,
    pub dependencies: Vec<(&'static str, String, Range)>,
}

pub struct Module {
    pub kind: &'static str,
    pub name: String,
    pub selection: Range,
    pub range: Range,
    pub parameters: Vec<String>,
    pub ports: Vec<String>,
    pub instances: Vec<Instance>,
    pub port_details: Vec<Port>,
    pub parameter_details: Vec<Parameter>,
    pub locals: Locals,
    pub conditional_header: bool,
    pub has_errors: bool,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Instance {
    pub generated: bool,
    #[serde(skip)]
    pub dimensions: Vec<String>,
    pub target: String,
    pub target_range: Range,
    pub name: String,
    pub range: Range,
    pub selection: Range,
    pub connected: Vec<String>,
    #[serde(skip)]
    pub port_bindings: Connections,
    #[serde(skip)]
    pub parameter_bindings: Connections,
    #[serde(skip)]
    pub has_errors: bool,
    /// Whitespace between empty parentheses, safe to replace without touching overrides.
    pub empty: Option<Range>,
}

pub fn contains(range: Range, p: Position) -> bool {
    range.start <= p && p < range.end
}

impl Module {
    pub fn connections(&self, indent: &str) -> String {
        self.ports
            .iter()
            .map(|name| format!(".{name}({name})"))
            .collect::<Vec<_>>()
            .join(&format!(",\n{indent}    "))
    }
}

fn child<'a>(node: Node<'a>, kind: &str) -> Option<Node<'a>> {
    let mut c = node.walk();
    let result = node.named_children(&mut c).find(|n| n.kind() == kind);
    result
}

fn identifier(src: &Source, n: Node<'_>) -> Option<String> {
    match n.kind() {
        "simple_identifier" if !n.is_missing() => Some(src.slice(n).into()),
        "escaped_identifier" => Some(format!("{} ", src.slice(n).trim_end())),
        _ => None,
    }
}

impl Analysis for Verilog {
    const SOURCE: &'static str = "one-hdl-lsp";
    const DIALECT: &'static str = "Verilog/SystemVerilog";
    fn targets(&self) -> Vec<&str> {
        self.modules
            .iter()
            .flat_map(|m| m.instances.iter().map(|i| i.target.as_str()))
            .collect()
    }
    fn language() -> tree_sitter::Language {
        tree_sitter_systemverilog::LANGUAGE.into()
    }

    fn visit(&mut self, src: &Source, n: Node<'_>, symbols: &mut Vec<DocumentSymbol>) {
        match n.kind() {
            "one_line_comment" => {
                let comment = src.slice(n);
                if comment.contains(".scala:") || comment.contains(".scala l") {
                    self.scala_comments.push(src.range(n));
                }
            }
            "package_declaration" => {
                if let Some(id) = n.child_by_field_name("name") {
                    self.packages.push((src.slice(id).into(), src.range(id)));
                }
            }
            "package_scope" | "package_import_item" => {
                if let Some(id) = n.named_child(0).filter(|id| identifier(src, *id).is_some()) {
                    self.dependencies
                        .push(("import", src.slice(id).into(), src.range(id)));
                }
            }
            "include_compiler_directive" => {
                if let Some(arg) = n.named_child(0) {
                    self.dependencies.push((
                        "include",
                        src.slice(arg).trim_matches(['"', '<', '>']).into(),
                        src.range(arg),
                    ));
                }
            }
            "module_declaration" | "interface_declaration" => {
                let interface = n.kind() == "interface_declaration";
                let header = if interface {
                    child(n, "interface_ansi_header")
                        .or_else(|| child(n, "interface_nonansi_header"))
                } else {
                    child(n, "module_ansi_header").or_else(|| child(n, "module_nonansi_header"))
                };
                let Some(header) = header else {
                    return;
                };
                let Some(name) = header
                    .child_by_field_name("name")
                    .filter(|n| !n.is_missing())
                else {
                    return;
                };
                symbols.push(src.symbol(
                    n,
                    name,
                    if interface {
                        SymbolKind::INTERFACE
                    } else {
                        SymbolKind::MODULE
                    },
                ));
                self.modules.push(Module {
                    kind: if interface { "interface" } else { "module" },
                    name: src.slice(name).into(),
                    selection: src.range(name),
                    range: src.range(n),
                    parameters: vec![],
                    ports: vec![],
                    instances: vec![],
                    port_details: vec![],
                    parameter_details: vec![],
                    locals: Locals::default(),
                    conditional_header: src.slice(header).contains('`'),
                    has_errors: n.has_error(),
                });
            }
            "ansi_port_declaration"
            | "port"
            | "param_assignment"
            | "type_assignment"
            | "input_declaration"
            | "output_declaration"
            | "inout_declaration"
            | "ref_declaration"
            | "simple_identifier"
            | "escaped_identifier"
            | "hierarchical_instance" => {
                let start = src.range(n).start;
                let Some(module) = self
                    .modules
                    .iter_mut()
                    .rev()
                    .find(|m| contains(m.range, start))
                else {
                    return;
                };

                match n.kind() {
                    "ansi_port_declaration" | "port" => module.port(src, n),
                    "param_assignment" | "type_assignment" => module.parameter(src, n),
                    "simple_identifier" | "escaped_identifier" => module.locals.visit(src, n),
                    "hierarchical_instance" => {
                        if let Some(instance) = instance(src, n) {
                            module.instances.push(instance)
                        }
                    }
                    _ => module.legacy_ports(src, n),
                }
            }
            _ => {}
        }
    }
}

fn instance(src: &Source, n: Node<'_>) -> Option<Instance> {
    let parent = n.parent()?;
    if !matches!(
        parent.kind(),
        "module_instantiation" | "interface_instantiation"
    ) {
        return None;
    }
    let target = parent.child_by_field_name("instance_type")?;
    let name = child(n, "name_of_instance")?.child_by_field_name("instance_name")?;
    let port_bindings = Connections::collect(src, n, false);
    let parameter_bindings = child(parent, "parameter_value_assignment")
        .map(|params| Connections::collect(src, params, true))
        .unwrap_or_default();
    let connected = child(n, "list_of_port_connections")
        .map(|list| {
            let mut cursor = list.walk();
            list.named_children(&mut cursor)
                .filter_map(|c| c.child_by_field_name("port_name"))
                .map(|p| src.slice(p).into())
                .collect()
        })
        .unwrap_or_default();
    let empty = child_token(n, "(")
        .zip(child_token(n, ")"))
        .and_then(|(open, close)| {
            (!n.has_error()
                && src.text()[open.end_byte()..close.start_byte()]
                    .trim()
                    .is_empty())
            .then(|| Range::new(src.range(open).end, src.range(close).start))
        });
    let mut enclosing = parent.parent();
    let mut generated = false;
    while let Some(node) = enclosing {
        match node.kind() {
            "module_declaration" => break,
            "generate_region"
            | "generate_block"
            | "loop_generate_construct"
            | "if_generate_construct"
            | "case_generate_construct" => {
                generated = true;
                break;
            }
            _ => enclosing = node.parent(),
        }
    }
    let owner = name.parent()?;
    let mut cursor = owner.walk();
    let dimensions = owner
        .named_children(&mut cursor)
        .filter(|d| d.kind() == "unpacked_dimension")
        .map(|d| src.slice(d).to_owned())
        .collect();
    Some(Instance {
        generated,
        dimensions,
        target: src.slice(target).into(),
        target_range: src.range(target),
        name: src.slice(name).into(),
        selection: src.range(name),
        range: src.range(n),
        connected,
        port_bindings,
        parameter_bindings,
        has_errors: parent.has_error(),
        empty,
    })
}

fn child_token<'a>(node: Node<'a>, kind: &str) -> Option<Node<'a>> {
    let mut cursor = node.walk();
    let result = node.children(&mut cursor).find(|n| n.kind() == kind);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use hdl_core::Document;

    fn parse(s: &str) -> Module {
        let (doc, errors) = Document::<Verilog>::parse(s.into(), 1).unwrap();
        assert!(errors.is_empty(), "{errors:?}");
        doc.analysis.modules.into_iter().next().unwrap()
    }

    #[test]
    fn ansi() {
        let m = parse(
            "module foo #(parameter int W=8, X=2, parameter Y=W+1)
            (input logic [W-1:0] a,b,output reg c);
            localparam Z=3;
            bar #(.W(W)) u(.a(a)),v();
        endmodule",
        );
        assert_eq!(m.parameters, ["W", "X", "Y"]);
        assert_eq!(m.ports, ["a", "b", "c"]);
        assert_eq!(m.instances.len(), 2);
        assert_eq!(m.instances[0].connected, ["a"]);
        assert!(m.instances[0].empty.is_none());
        assert!(m.instances[1].empty.is_some());
        assert_eq!(m.instances[1].name, "v");
        assert_eq!(m.instances[1].target, "bar");
        let top = parse(&format!("module top; {} endmodule", m.instantiate()));
        assert_eq!(top.instances[0].connected, m.ports);
    }
    #[test]
    fn legacy() {
        let m = parse("module foo(a,b,c); parameter W=1; input a,b; output c; bar u(); endmodule");
        assert_eq!(m.ports, ["a", "b", "c"]);
        assert_eq!(m.parameters, ["W"]);
        assert_eq!(m.instances[0].target, "bar");
    }
}

#[cfg(test)]
mod edits {
    use super::*;
    use hdl_core::Document;
    use lsp_types::TextDocumentContentChangeEvent;

    #[test]
    fn incremental_index_matches_reparse() {
        let (doc, _) =
            Document::<Verilog>::parse("/*🚀*/ module a; leaf u(); endmodule".into(), 1).unwrap();
        let edit = TextDocumentContentChangeEvent {
            range: Some(Range::new(Position::new(0, 17), Position::new(0, 21))),
            range_length: None,
            text: "child".into(),
        };
        let (next, errors) = doc.change(vec![edit], 2).unwrap();
        assert!(errors.is_empty());
        assert_eq!(
            next.source().text(),
            "/*🚀*/ module a; child u(); endmodule"
        );
        assert_eq!(next.analysis.modules[0].instances[0].target, "child");
        assert_eq!(doc.analysis.modules[0].instances[0].target, "leaf");
        let (fresh, _) = Document::<Verilog>::parse(next.source().text().into(), 2).unwrap();
        assert_eq!(fresh.symbols, next.symbols);
    }
}
