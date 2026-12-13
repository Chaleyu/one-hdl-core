use crate::scala::{arg, call, field, member, new_type};
use crate::Member;
use hdl_core::Source;
use tree_sitter::Node;

pub(crate) fn declaration(
    src: &Source,
    n: Node<'_>,
    bundle: bool,
    prefix: &str,
    fields: &mut Vec<Member>,
) {
    let Some(name) = field(n, "pattern").filter(|v| v.kind() == "identifier") else {
        return;
    };
    let Some(expr) = field(n, "value") else {
        return;
    };
    let op = call(src, expr);
    let kind = match op {
        Some("IO") => "io",
        Some("Module" | "Instantiate") => "instance",
        Some("Reg" | "RegInit" | "RegNext" | "RegEnable") => "register",
        Some("Wire" | "WireDefault" | "WireInit") => "wire",
        _ if bundle => "port",
        _ => return,
    };
    let mut m = member(src, n, name, kind, Some(expr));
    m.name = format!("{prefix}{}", m.name);
    let mut inner = if matches!(kind, "io" | "instance") {
        arg(expr)
    } else {
        Some(expr)
    };
    if let Some(value) = inner {
        m.direction = match call(src, value) {
            Some("Input") => Some("input"),
            Some("Output") => Some("output"),
            Some("Flipped") => Some("flipped"),
            _ => None,
        };
        if m.direction.is_some() {
            inner = arg(value)
        }
    }
    if let Some(value) = inner {
        if let Some(ty) = new_type(value) {
            let ty_name = src.slice(ty);
            if ty_name == "Bundle" && kind == "io" {
                let nested = format!("{}.", m.name);
                fields.push(m);
                if let Some(body) = value
                    .named_children(&mut value.walk())
                    .find(|v| v.kind() == "template_body")
                {
                    for child in body
                        .named_children(&mut body.walk())
                        .filter(|v| v.kind() == "val_definition")
                    {
                        declaration(src, child, true, &nested, fields)
                    }
                }
                return;
            }
            m.target = Some(ty_name.split('[').next().unwrap_or(ty_name).to_owned());
            m.target_range = Some(src.range(ty));
        } else if kind == "io" || kind == "port" {
            m.kind = "port";
            m.data_type = Some(src.slice(value).to_owned());
            if matches!(call(src, value), Some("UInt" | "SInt" | "Bits")) {
                m.width = arg(value)
                    .and_then(|w| src.slice(w).strip_suffix(".W"))
                    .map(str::to_owned);
            }
        }
    }
    fields.push(m);
}
