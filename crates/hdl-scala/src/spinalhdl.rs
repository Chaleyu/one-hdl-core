//! SpinalHDL declarations. Only explicit constructors become instance candidates.
use crate::scala::{arg, call, field, member, new_type};
use crate::Member;
use hdl_core::Source;
use tree_sitter::Node;

fn set_type(member: &mut Member, ty: &str) {
    member.data_type = Some(ty.to_owned());
    let Some(("UInt" | "SInt" | "Bits", args)) = ty.split_once('(') else {
        return;
    };
    let Some(width) = args.strip_suffix(')').map(str::trim) else {
        return;
    };
    member.width = width
        .strip_suffix("bits")
        .or_else(|| width.strip_suffix("bit"))
        .filter(|n| n.ends_with(char::is_whitespace))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
}

fn direction(word: &str) -> Option<&'static str> {
    match word {
        "in" => Some("input"),
        "out" => Some("output"),
        "inout" => Some("inout"),
        "master" => Some("master"),
        "slave" => Some("slave"),
        _ => None,
    }
}

// The Scala parser represents 'in UInt(8 bits)' as an infix operation with
// 'UInt' as its operator. 'in port UInt(8 bits)' has 'port' as the operator.
fn directed(src: &Source, expr: Node<'_>) -> Option<(&'static str, String)> {
    if let Some(op) = call(src, expr) {
        return Some((direction(op)?, src.slice(arg(expr)?).into()));
    }
    if expr.kind() != "infix_expression" {
        return None;
    }
    let dir = direction(src.slice(field(expr, "left")?))?;
    let op = field(expr, "operator")?;
    let right = field(expr, "right")?;
    let ty = if src.slice(op) == "port" {
        src.slice(right).to_owned()
    } else {
        format!("{}{}", src.slice(op), src.slice(right))
    };
    Some((dir, ty))
}

fn constructor(expr: Node<'_>) -> Option<Node<'_>> {
    new_type(expr).or_else(|| {
        let ty = expr.named_child(0)?;
        (expr.kind() == "instance_expression" && ty.kind() == "compound_type")
            .then(|| field(ty, "base"))
            .flatten()
    })
}

fn classify(src: &Source, expr: Node<'_>, bundle: bool, m: &mut Member) -> bool {
    if let Some((dir, ty)) = directed(src, expr) {
        m.kind = "port";
        m.direction = Some(dir);
        set_type(m, &ty);
        return true;
    }
    // Keep the original initializer for hover but inspect the register itself.
    let value = if expr.kind() == "infix_expression"
        && field(expr, "operator").is_some_and(|op| src.slice(op) == "init")
    {
        field(expr, "left").unwrap_or(expr)
    } else if field(expr, "function").is_some_and(|f| src.slice(f).ends_with(".init")) {
        field(expr, "function")
            .and_then(|f| field(f, "value"))
            .unwrap_or(expr)
    } else {
        expr
    };
    if let Some(ty) = constructor(value) {
        let target = src.slice(ty).split('[').next().unwrap_or_default();
        m.kind = match target.rsplit('.').next().unwrap_or_default() {
            "Bundle" => "io",
            "Area" => "area",
            "ClockDomain" => "clockDomain",
            "ClockingArea" => "clockingArea",
            "StateMachine" => "stateMachine",
            "State" | "StateDelay" | "StateFsm" => "state",
            "Mem" => "memory",
            _ => {
                m.target = Some(target.into());
                m.target_range = Some(src.range(ty));
                if bundle || m.name == "io" {
                    "io"
                } else {
                    "instance"
                }
            }
        };
        return true;
    }
    match call(src, value) {
        Some("Reg" | "RegInit" | "RegNext" | "RegNextWhen") => {
            m.kind = "register";
            if call(src, value) == Some("Reg") {
                if let Some(ty) = arg(value) {
                    set_type(m, src.slice(ty))
                }
            }
        }
        Some("Mem") => {
            m.kind = "memory";
            if let Some(ty) = arg(value) {
                set_type(m, src.slice(ty))
            }
        }
        Some("ClockDomain" | "external" | "internal")
            if src.slice(value).starts_with("ClockDomain") =>
        {
            m.kind = "clockDomain"
        }
        Some("Stream" | "Flow") => {
            m.kind = if bundle { "port" } else { "channel" };
            set_type(m, src.slice(value));
        }
        Some("Bool" | "UInt" | "SInt" | "Bits" | "Vec" | "Analog") => {
            m.kind = if bundle { "port" } else { "wire" };
            set_type(m, src.slice(value));
        }
        // A case class Bundle can be constructed via its companion's apply.
        Some(name) if m.name == "io" && name.starts_with(char::is_uppercase) => {
            let Some(ty) = field(value, "function") else {
                return false;
            };
            m.kind = "io";
            m.target = Some(src.slice(ty).into());
            m.target_range = Some(src.range(ty));
        }
        _ => return false,
    }
    true
}

pub(crate) fn declaration(
    src: &Source,
    n: Node<'_>,
    bundle: bool,
    prefix: &str,
    fields: &mut Vec<Member>,
) {
    let (Some(pattern), Some(expr)) = (field(n, "pattern"), field(n, "value")) else {
        return;
    };
    let mut names = pattern.walk();
    let names: Vec<_> = match pattern.kind() {
        "identifier" => vec![pattern],
        "identifiers" => pattern
            .named_children(&mut names)
            .filter(|c| c.kind() == "identifier")
            .collect(),
        _ => return,
    };
    for id in names {
        let mut m = member(src, n, id, "wire", Some(expr));
        if !classify(src, expr, bundle, &mut m) {
            continue;
        }
        m.name.insert_str(0, prefix);
        // Avoid multiplying nested trees for multi-name declarations.
        let nested = pattern.kind() == "identifier"
            && matches!(m.kind, "io" | "area" | "clockingArea" | "stateMachine");
        let is_io = m.kind == "io";
        let path = nested.then(|| format!("{}.", m.name));
        fields.push(m);
        if let Some(path) = path {
            if let Some(body) = expr
                .named_children(&mut expr.walk())
                .find(|v| v.kind() == "template_body")
            {
                for val in body
                    .named_children(&mut body.walk())
                    .filter(|v| v.kind() == "val_definition")
                {
                    declaration(src, val, is_io, &path, fields);
                }
            }
        }
    }
}
