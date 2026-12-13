use super::{literal, Command};
use hdl_core::Source;
use lsp_types::Range;
use serde::Serialize;
use tree_sitter::Node;

/// One statement per record, preserving duplicate and conflicting constraints.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Constraint {
    pub port: String,
    pub port_range: Range,
    pub range: Range,
    pub package_pin: Option<String>,
    pub iostandard: Option<String>,
    pub clock_name: Option<String>,
    pub period_ns: Option<String>,
}

fn selector<'a>(src: &Source, n: Node<'a>) -> Option<(String, Node<'a>)> {
    if n.kind() != "command_substitution" || n.named_child_count() != 1 {
        return None;
    }
    let cmd = n.named_child(0)?;
    let name = cmd.child_by_field_name("name")?;
    let args = cmd.child_by_field_name("arguments")?;
    if !super::static_name(cmd, name)
        || cmd.start_byte() != name.start_byte()
        || src.slice(name) != "get_ports"
        || args.named_child_count() != 1
        || src.slice(n).contains(';')
    {
        return None;
    }
    let port = args.named_child(0)?;
    let text = literal(src, port)?;
    let simple = |s: &str| {
        !s.is_empty()
            && !s.starts_with('-')
            && s.chars()
                .all(|c| c.is_alphanumeric() || "_./:#-".contains(c))
    };
    if !simple(&text) {
        let (base, bit) = text.strip_suffix(']')?.rsplit_once('[')?;
        if !simple(base) || bit.is_empty() || !bit.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
    }
    Some((text, port))
}

fn property(f: &mut Constraint, key: &str, value: &str) -> Result<(), &'static str> {
    if value.is_empty()
        || !value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c))
    {
        return Err("nonLiteralProperty");
    }
    let slot = match key {
        "PACKAGE_PIN" => &mut f.package_pin,
        "IOSTANDARD" => &mut f.iostandard,
        _ => return Err("unsupportedProperty"),
    };
    if slot.is_some() {
        return Err("duplicateProperty");
    }
    *slot = Some(value.to_owned());
    Ok(())
}

pub(super) fn extract<'a>(
    src: &Source,
    n: Node<'a>,
    c: &Command,
    words: &[Node<'a>],
) -> Result<(Constraint, Node<'a>), &'static str> {
    if n.has_error()
        || words
            .windows(2)
            .any(|w| w[0].end_byte() == w[1].start_byte())
    {
        return Err("invalidArguments");
    }
    let (&target, rest) = words.split_last().ok_or("missingTarget")?;
    let (port, node) = selector(src, target).ok_or("nonLiteralOrMultipleTargets")?;
    let mut fact = Constraint {
        port,
        port_range: src.range(node),
        range: c.range,
        package_pin: None,
        iostandard: None,
        clock_name: None,
        period_ns: None,
    };
    let args = c.arguments[..rest.len()]
        .iter()
        .map(|a| a.literal.as_deref().ok_or("dynamicArgument"))
        .collect::<Result<Vec<_>, _>>()?;
    match (c.name.as_str(), args.as_slice()) {
        ("set_property", ["-dict", dict]) if rest[1].kind() == "braced_word" => {
            let values = dict.split_whitespace().collect::<Vec<_>>();
            let (pairs, remainder) = values.as_chunks::<2>();
            if pairs.is_empty() || !remainder.is_empty() {
                return Err("invalidDictionary");
            }
            for [key, value] in pairs {
                property(&mut fact, key, value)?;
            }
        }
        ("set_property", [key, val]) => property(&mut fact, key, val)?,
        ("create_clock", mut opts) => {
            while let [flag, value, tail @ ..] = opts {
                match *flag {
                    "-period"
                        if fact.period_ns.is_none()
                            && value.parse::<f64>().is_ok_and(|v| v.is_finite() && v > 0.0) =>
                    {
                        fact.period_ns = Some(value.to_string())
                    }
                    "-name"
                        if fact.clock_name.is_none()
                            && !value.is_empty()
                            && !value.starts_with('-') =>
                    {
                        fact.clock_name = Some(value.to_string())
                    }
                    _ => return Err("unsupportedClockOptions"),
                }
                opts = tail;
            }
            if !opts.is_empty() || fact.period_ns.is_none() {
                return Err("invalidClock");
            }
        }
        _ => return Err("unsupportedArguments"),
    }
    Ok((fact, node))
}
