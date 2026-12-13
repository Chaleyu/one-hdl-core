//! Recognize only side-effect-free, single-return automatic integral functions.
use super::{child, children};
use hdl_core::Source;
use hdl_elab::sv::{Function, Shape};
use tree_sitter::Node;

pub(super) fn single_return(src: &Source, n: Node) -> Option<Function> {
    if n.has_error() || src.slice(child(n, "lifetime")?) != "automatic" {
        return None;
    }
    let body = child(n, "function_body_declaration")?;
    let ty = src.slice(child(body, "data_type_or_void")?);
    if !matches!(ty, "int" | "integer") {
        return None;
    }
    let mut inputs = Vec::new();
    let mut result = None;
    for item in children(body) {
        match item.kind() {
            "data_type_or_void" | "simple_identifier" => (),
            "tf_port_list" => {
                for port in children(item) {
                    if port.kind() != "tf_port_item"
                        || src.slice(child(port, "data_type_or_implicit")?) != ty
                        || child(port, "tf_port_direction").is_some_and(|d| src.slice(d) != "input")
                        || child(port, "variable_dimension").is_some()
                        || child(port, "expression").is_some()
                    {
                        return None;
                    }
                    let name = src.slice(port.child_by_field_name("name")?).to_owned();
                    if inputs.iter().any(|(n, _)| n == &name) {
                        return None;
                    }
                    inputs.push((name, Shape::INT));
                }
            }
            "function_statement_or_null" if result.is_none() => {
                let mut stmt = item;
                for kind in [
                    "function_statement",
                    "statement",
                    "statement_item",
                    "jump_statement",
                    "expression",
                ] {
                    stmt = child(stmt, kind)?;
                }
                result = Some(src.slice(stmt).to_owned());
            }
            _ => return None,
        }
    }
    Some(Function {
        inputs,
        result: Shape::INT,
        body: result?,
        two_state: ty == "int",
    })
}
