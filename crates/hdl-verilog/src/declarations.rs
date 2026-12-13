use super::{child, identifier, Module};
use hdl_core::Source;
use lsp_types::Range;
use serde::Serialize;
use tree_sitter::Node;

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Port {
    pub name: String,
    pub selection: Range,
    pub range: Range,
    pub direction: Option<String>,
    pub data_type: Option<String>,
    pub packed_dimensions: Vec<String>,
    pub unpacked_dimensions: Vec<String>,
    #[serde(skip)]
    pub header_name: Range,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Parameter {
    pub name: String,
    pub selection: Range,
    pub range: Range,
    pub kind: &'static str,
    pub data_type: Option<String>,
    pub default_expression: Option<String>,
    #[serde(skip)]
    pub(crate) literal_default: bool,
    pub unpacked_dimensions: Vec<String>,
}

// Parentheses, unary operators and identifiers must not become literal overrides.
fn literal(mut node: Node<'_>) -> bool {
    loop {
        if matches!(
            node.kind(),
            "integral_number" | "unbased_unsized_literal" | "real_number" | "string_literal"
        ) {
            return true;
        }
        let Some(inner) = node.named_child(0) else {
            return false;
        };
        if inner.byte_range() != node.byte_range() {
            return false;
        }
        node = inner;
    }
}

fn dimensions(src: &Source, id: Node<'_>) -> Vec<String> {
    let mut dims = Vec::new();
    let mut next = id.next_named_sibling();
    while let Some(n) = next {
        if !n.is_extra() {
            if !n.kind().ends_with("_dimension") {
                break;
            }
            dims.push(src.slice(n).into());
        }
        next = n.next_named_sibling();
    }
    dims
}

// Follow the type wrapper only. Dimensions nested inside a struct member
// or a parameter expression are not dimensions of this port.
fn port_type(src: &Source, ty: Node<'_>) -> (Option<String>, Vec<String>) {
    let mut current = ty;
    let mut dims = Vec::new();
    let mut end = ty.end_byte();
    loop {
        let mut inner = None;
        for n in current.named_children(&mut current.walk()) {
            match n.kind() {
                "packed_dimension" => {
                    end = end.min(n.start_byte());
                    dims.push(src.slice(n).to_owned());
                }
                "data_type_or_implicit" | "implicit_data_type" | "data_type" => inner = Some(n),
                _ => {}
            }
        }
        let Some(next) = inner else { break };
        current = next;
    }
    let text = src.text()[ty.start_byte()..end].trim();
    ((!text.is_empty()).then(|| text.into()), dims)
}

fn type_node(n: Node<'_>) -> Option<Node<'_>> {
    let mut cursor = n.walk();
    let result = n.named_children(&mut cursor).find(|c| {
        matches!(
            c.kind(),
            "net_port_type" | "variable_port_type" | "data_type" | "data_type_or_implicit"
        )
    });
    result
}

pub(super) fn local_type(src: &Source, assignment: Node<'_>) -> Option<String> {
    let list = assignment.parent()?;
    let decl = list.parent()?;
    if !matches!(decl.kind(), "data_declaration" | "net_declaration")
        || !dimensions(src, assignment.named_child(0)?).is_empty()
    {
        return None;
    }
    let mut parent = decl.parent()?;
    while matches!(
        parent.kind(),
        "module_item" | "module_or_generate_item" | "package_or_generate_item_declaration"
    ) {
        parent = parent.parent()?;
    }
    if parent.kind() != "module_declaration" {
        return None;
    }
    Some(
        src.text()[decl.start_byte()..list.start_byte()]
            .trim()
            .to_owned(),
    )
}

impl Port {
    fn update_type(&mut self, src: &Source, header: Node<'_>) {
        if header.kind() == "interface_port_header" {
            self.data_type = Some(src.slice(header).into());
        } else if let Some(ty) = type_node(header) {
            (self.data_type, self.packed_dimensions) = port_type(src, ty);
        }
    }
    pub fn description(&self) -> String {
        [
            self.direction.as_deref().unwrap_or(""),
            self.data_type.as_deref().unwrap_or(""),
            &self.packed_dimensions.concat(),
            &self.name,
            &self.unpacked_dimensions.concat(),
        ]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
    }
}

impl Parameter {
    pub fn description(&self) -> String {
        let ty = self
            .data_type
            .as_deref()
            .map(|t| format!("{t} "))
            .unwrap_or_default();
        let default = self
            .default_expression
            .as_deref()
            .map(|d| format!(" = {d}"))
            .unwrap_or_default();
        format!("parameter {ty}{}{default}", self.declarator())
    }
    pub fn declarator(&self) -> String {
        format!("{}{}", self.name, self.unpacked_dimensions.concat())
    }
}

impl Module {
    pub(crate) fn port(&mut self, src: &Source, n: Node<'_>) {
        let Some(id) = n
            .child_by_field_name("port_name")
            .or_else(|| n.named_child(0))
        else {
            return;
        };
        let Some(name) = identifier(src, id) else {
            return;
        };
        let mut p = Port {
            name: name.clone(),
            range: src.range(n),
            selection: src.range(id),
            header_name: src.range(id),
            direction: None,
            data_type: None,
            packed_dimensions: vec![],
            unpacked_dimensions: dimensions(src, id),
        };
        if n.kind() == "ansi_port_declaration" {
            let header = n
                .named_children(&mut n.walk())
                .find(|c| c.kind().ends_with("_port_header"));
            if let Some(header) = header {
                p.direction = child(header, "port_direction").map(|d| src.slice(d).into());
                p.update_type(src, header);
            } else if let Some(prev) = self.port_details.last() {
                p.direction.clone_from(&prev.direction);
                p.data_type.clone_from(&prev.data_type);
                p.packed_dimensions.clone_from(&prev.packed_dimensions);
            }
        }
        self.ports.push(name);
        self.port_details.push(p);
    }

    pub(crate) fn legacy_ports(&mut self, src: &Source, n: Node<'_>) {
        if n.parent().is_none_or(|p| p.kind() != "port_declaration") {
            return;
        }
        let Some(list) = n
            .named_children(&mut n.walk())
            .find(|c| c.kind().starts_with("list_of_"))
        else {
            return;
        };
        for id in list.named_children(&mut list.walk()) {
            let Some(name) = identifier(src, id) else {
                continue;
            };
            let Some(p) = self.port_details.iter_mut().find(|p| p.name == name) else {
                continue;
            };
            p.selection = src.range(id);
            p.range = src.range(n);
            p.direction = Some(n.kind().trim_end_matches("_declaration").into());
            p.update_type(src, n);
            p.unpacked_dimensions = dimensions(src, id);
        }
    }

    pub(crate) fn parameter(&mut self, src: &Source, n: Node<'_>) {
        let Some(id) = n.named_child(0) else { return };
        let Some(name) = identifier(src, id) else {
            return;
        };
        let mut parent = n.parent();
        let mut decl = n;
        while let Some(p) = parent {
            match p.kind() {
                "module_declaration" | "interface_declaration" => break,
                "parameter_declaration" | "parameter_port_declaration" => decl = p,
                "list_of_param_assignments"
                | "list_of_type_assignments"
                | "type_parameter_declaration"
                | "parameter_port_list"
                | "module_ansi_header"
                | "module_nonansi_header"
                | "interface_ansi_header"
                | "interface_nonansi_header"
                | "module_item"
                | "interface_item" => {}
                _ => return,
            }
            parent = p.parent();
        }
        let is_type = n.kind() == "type_assignment";
        let ty = child(decl, "parameter_declaration").unwrap_or(decl);
        let data_type = if is_type {
            Some("type".into())
        } else {
            type_node(ty).map(|v| src.slice(v).to_owned())
        };
        let value = n
            .child_by_field_name("value")
            .or_else(|| child(n, "constant_param_expression"));
        self.parameter_details.push(Parameter {
            name: name.clone(),
            selection: src.range(id),
            range: src.range(decl),
            kind: if is_type { "type" } else { "value" },
            data_type,
            literal_default: value.is_some_and(literal),
            default_expression: value
                .filter(|v| !v.is_missing())
                .map(|v| src.slice(v).to_owned()),
            unpacked_dimensions: dimensions(src, id),
        });
        self.parameters.push(name);
    }
}
