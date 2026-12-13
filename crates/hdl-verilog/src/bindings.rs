use super::{child, child_token, identifier};
use hdl_core::Source;
use lsp_types::Range;
use tree_sitter::Node;

#[derive(Debug, Clone, PartialEq)]
pub struct Binding {
    pub name: String,
    pub selection: Range,
}

#[derive(Default)]
pub struct Connections {
    pub names: Vec<Binding>,
    pub range: Option<Range>,
    pub append_after: Option<Range>,
    pub mixed: bool,
    pub actuals: Vec<hdl_core::interface::Actual>,
    pub incomplete: bool,
    pub arguments: Vec<Range>,
}

impl Connections {
    pub(crate) fn collect(src: &Source, n: Node<'_>, parameters: bool) -> Self {
        let mut result = Self::default();
        let (list, entry) = if parameters {
            result.range = Some(src.range(n));
            (
                "list_of_parameter_value_assignments",
                "named_parameter_assignment",
            )
        } else {
            ("list_of_port_connections", "named_port_connection")
        };
        // Preprocessor directives can hide additional or duplicate connections.
        result.mixed = src.slice(n).contains('`');
        if let Some(list) = child(n, list) {
            result.incomplete = result.mixed || list.has_error();
            let mut slot = 0;
            for conn in list.children(&mut list.walk()).filter(|c| !c.is_extra()) {
                if conn.kind() == "," {
                    slot += 1;
                    continue;
                }
                if conn.kind() != entry {
                    result.mixed = true;
                    if matches!(
                        conn.kind(),
                        "ordered_parameter_assignment" | "ordered_port_connection"
                    ) {
                        result.actuals.push(hdl_core::interface::Actual {
                            name: None,
                            slot,
                            range: src.range(conn),
                            expression: src.slice(conn).trim().into(),
                        });
                    } else {
                        result.incomplete = true;
                    }
                    continue;
                }
                if let Some(open) = child_token(conn, "(") {
                    let end = child_token(conn, ")")
                        .map(|close| src.range(close).start)
                        .unwrap_or(src.range(conn).end);
                    result.arguments.push(Range::new(src.range(open).end, end));
                }
                let id = if parameters {
                    conn.named_children(&mut conn.walk())
                        .find(|c| matches!(c.kind(), "simple_identifier" | "escaped_identifier"))
                } else {
                    conn.child_by_field_name("port_name")
                };
                if let Some((id, name)) =
                    id.and_then(|id| identifier(src, id).map(|name| (id, name)))
                {
                    let expression = match (child_token(conn, "("), child_token(conn, ")")) {
                        (Some(open), Some(close)) if open.end_byte() <= close.start_byte() => src
                            .text()[open.end_byte()..close.start_byte()]
                            .trim()
                            .to_owned(),
                        _ => name.clone(),
                    };
                    result.actuals.push(hdl_core::interface::Actual {
                        name: Some(name.clone()),
                        slot,
                        range: src.range(id),
                        expression,
                    });
                    result.names.push(Binding {
                        name,
                        selection: src.range(id),
                    });
                    result.append_after = Some(src.range(conn));
                } else if !conn.has_error() {
                    result.incomplete = true;
                    result.mixed = true;
                }
            }
        }
        result
    }
}
