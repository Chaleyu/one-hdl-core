//! Pure SystemVerilog text previews. Nothing is written or executed here.
use super::{Instance, Module, Port};
use std::collections::BTreeSet;

#[derive(Default, Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ParameterStyle {
    #[default]
    SameName,
    LiteralDefaults,
}

pub struct Preview {
    pub text: String,
    pub warnings: Vec<String>,
}

fn signal(port: &Port, warnings: &mut Vec<String>) -> String {
    let name = &port.name;
    let raw = port.data_type.as_deref().unwrap_or("");
    if port.direction.is_none() {
        warnings.push(format!("{name}: supply the interface or port declaration"));
        return format!("// TODO: declare {name}");
    }
    let ty = raw
        .strip_prefix("wire ")
        .or_else(|| raw.strip_prefix("var "))
        .unwrap_or(raw);
    let ty = match ty {
        "" | "wire" | "reg" | "var" => "logic".to_owned(),
        "signed" | "unsigned" => format!("logic {ty}"),
        s if s.starts_with("reg ") => format!("logic {}", &s[4..]),
        other => other.to_owned(),
    };
    let net = if port.direction.as_deref() == Some("inout") {
        "wire "
    } else {
        ""
    };
    let packed = port.packed_dimensions.concat();
    let suffix = port.unpacked_dimensions.concat();
    let space = if packed.is_empty() { "" } else { " " };
    format!("{net}{ty}{space}{packed} {name}{suffix};")
}

impl Module {
    pub fn instantiate(&self) -> String {
        self.instance_preview(ParameterStyle::SameName).text
    }

    pub fn instance_preview(&self, style: ParameterStyle) -> Preview {
        let mut warnings = vec![];
        let mut assignments = vec![];
        for p in &self.parameter_details {
            let name = &p.name;
            let value = match (style, p.default_expression.as_deref()) {
                (_, None) => {
                    warnings.push(format!("{name}: supply a required parameter"));
                    name.as_str()
                }
                (ParameterStyle::SameName, _) => name.as_str(),
                (ParameterStyle::LiteralDefaults, Some(v))
                    if p.kind == "value" && p.literal_default =>
                {
                    v
                }
                _ => {
                    warnings.push(format!("{name}: omitted override to preserve the declaration's default in its own scope"));
                    continue;
                }
            };
            assignments.push(format!(".{name}({value})"));
        }
        let params = if assignments.is_empty() {
            String::new()
        } else {
            format!(" #(\n    {}\n)", assignments.join(",\n    "))
        };
        let ports = if self.ports.is_empty() {
            String::new()
        } else {
            format!("\n    {}\n", self.connections(""))
        };
        let name = &self.name;
        let label = if name.starts_with('\\') {
            "dut".to_owned()
        } else {
            format!("u_{name}")
        };
        Preview {
            text: format!("{name}{params} {label}({ports});"),
            warnings,
        }
    }

    pub fn testbench(&self, style: ParameterStyle) -> Preview {
        let Preview {
            text: instance,
            mut warnings,
        } = self.instance_preview(style);
        let label = if self.name.starts_with('\\') {
            "tb_dut".to_owned()
        } else {
            format!("tb_{}", self.name)
        };
        let mut lines = vec![format!("module {label};")];
        for p in &self.parameter_details {
            let name = p.declarator();
            let Some(default) = &p.default_expression else {
                lines.push(format!("    // TODO: define {name}"));
                continue;
            };
            if p.kind == "type" {
                lines.push(format!("    typedef {default} {name};"));
            } else {
                let ty = p
                    .data_type
                    .as_deref()
                    .map(|t| format!("{t} "))
                    .unwrap_or_default();
                lines.push(format!("    localparam {ty}{name} = {default};"));
            }
        }
        for p in &self.port_details {
            lines.push(format!("    {}", signal(p, &mut warnings)));
        }
        lines.push(String::new());
        lines.extend(instance.lines().map(|s| format!("    {s}")));
        lines.push(
            "\n    // TODO: provide clock, reset and stimulus for this DUT.\nendmodule\n".into(),
        );
        Preview {
            text: lines.join("\n"),
            warnings,
        }
    }

    /// Only offer an edit for an unambiguous, purely named or empty list.
    pub fn missing_ports<'a>(&'a self, instance: &Instance) -> Option<Vec<&'a str>> {
        let connected = &instance.port_bindings;
        if self.has_errors
            || self.conditional_header
            || instance.has_errors
            || connected.mixed
            || instance.empty.is_none() && connected.append_after.is_none()
        {
            return None;
        }
        let mut remaining: BTreeSet<_> = self.ports.iter().map(String::as_str).collect();
        if remaining.len() != self.ports.len() {
            return None;
        }
        for b in &connected.names {
            if !remaining.remove(b.name.as_str()) {
                return None;
            }
        }
        if remaining.is_empty() {
            return None;
        }
        Some(
            self.ports
                .iter()
                .map(String::as_str)
                .filter(|name| remaining.contains(name))
                .collect(),
        )
    }
}
