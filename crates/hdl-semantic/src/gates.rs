use super::{child, children};
use hdl_core::Source;
use hdl_elab::generate::Gate;
use std::collections::BTreeMap;
use tree_sitter::Node;

fn loop_gate(s: &Source, n: Node, label: String) -> Option<Gate> {
    let text = |x: Node| s.slice(x).trim().to_string();
    if n.kind() == "for_generate_statement" {
        let param = child(child(n, "for_loop")?, "parameter_specification")?;
        let variable = text(param.named_child(0)?);
        let range = child(param, "simple_range")?;
        let initial = text(range.named_child(0)?);
        let end = text(range.named_child(1)?);
        let down = s
            .slice(range)
            .to_ascii_lowercase()
            .split_whitespace()
            .any(|w| w == "downto");
        let condition = format!("{variable} {} ({end})", if down { ">=" } else { "<=" });
        let next = format!("{variable} {} 1", if down { "-" } else { "+" });
        return Some(Gate::For {
            label,
            variable,
            initial,
            condition,
            next,
        });
    }
    let init = child(n, "genvar_initialization")?;
    let variable = text(init.named_child(0)?);
    let initial = text(child(init, "constant_expression")?);
    let condition = text(child(n, "constant_expression")?);
    let step = text(child(n, "genvar_iteration")?).replace(char::is_whitespace, "");
    let v = &variable;
    let next = if step == format!("{v}++") || step == format!("++{v}") {
        format!("{v}+1")
    } else if step == format!("{v}--") || step == format!("--{v}") {
        format!("{v}-1")
    } else if let Some(add) = step.strip_prefix(&format!("{v}+=")) {
        format!("{v}+({add})")
    } else if let Some(sub) = step.strip_prefix(&format!("{v}-=")) {
        format!("{v}-({sub})")
    } else {
        step.strip_prefix(&format!("{v}="))?.into()
    };
    Some(Gate::For {
        label,
        variable,
        initial,
        condition,
        next,
    })
}

fn one(
    s: &Source,
    n: Node,
    branch: Node,
    out: &mut Vec<Gate>,
    numbers: &BTreeMap<usize, usize>,
) -> Option<()> {
    let label = || {
        child(n, "label_declaration")
            .and_then(|x| x.named_child(0))
            .map(|v| s.slice(v).to_owned())
    };
    let implicit = || {
        let owner = match n.kind() {
            "if_generate_construct" => n.parent()?,
            "case_generate_item" => n.parent()?.parent()?,
            "loop_generate_construct" => n,
            _ => return None,
        };
        numbers.get(&owner.id()).map(|i| format!("genblk{i}"))
    };
    let block = || {
        branch
            .child_by_field_name("name")
            .map(|v| s.slice(v).to_owned())
            .or_else(implicit)
    };
    match n.kind() {
        "loop_generate_construct" | "for_generate_statement" => {
            out.push(loop_gate(
                s,
                n,
                block()
                    .or_else(label)
                    .unwrap_or_else(|| format!("gen_{}", n.start_byte())),
            )?);
        }
        "if_generate_construct" => {
            if let Some(x) = block() {
                out.push(Gate::Label(x));
            }
            let test = child(n, "constant_expression")?;
            out.push(Gate::Test(
                s.slice(test).into(),
                child(n, "generate_block")? == branch,
            ));
        }
        "case_generate_construct" => {
            let test = s.slice(child(n, "constant_expression")?);
            let mut others = vec![];
            for item in children(n).filter(|x| x.kind() == "case_generate_item") {
                let choices: Vec<_> = children(item)
                    .filter(|c| c.kind() == "constant_expression")
                    .map(|c| format!("({test})===({})", s.slice(c)))
                    .collect();
                if item == branch && !choices.is_empty() {
                    out.push(Gate::Test(choices.join("||"), true));
                    return Some(());
                }
                others.extend(choices);
            }
            if !others.is_empty() {
                out.push(Gate::Test(others.join("||"), false));
            }
        }
        "case_generate_item" => {
            if let Some(x) = block() {
                out.push(Gate::Label(x));
            }
        }
        "if_generate" | "elsif_generate" => {
            let test = children(n).find(|c| c.kind() != "label_declaration")?;
            out.push(Gate::Test(
                s.slice(test).into(),
                branch.kind() == "generate_body",
            ));
        }
        "case_generate_block" => {
            let selector = s.slice(n.parent()?.named_child(1)?);
            let mut all = Vec::new();
            for arm in children(n).filter(|a| a.kind() == "case_generate_alternative") {
                let expr = children(arm).find(|x| x.kind() != "label_declaration")?;
                if expr.kind() == "OTHERS" {
                    continue;
                }
                let choices: Vec<_> = s
                    .slice(expr)
                    .split('|')
                    .map(|v| format!("({selector})=({v})"))
                    .collect();
                if arm == branch {
                    out.push(Gate::Test(choices.join(" or "), true));
                    return Some(());
                }
                all.extend(choices);
            }
            if !all.is_empty() {
                out.push(Gate::Test(all.join(" or "), false));
            }
        }
        "if_generate_statement" | "case_generate_statement" => {
            if let Some(label) = label() {
                out.push(Gate::Label(label));
            }
        }
        _ => {}
    }
    Some(())
}

pub fn collect(s: &Source, mut node: Node, numbers: &BTreeMap<usize, usize>) -> Vec<Gate> {
    let mut out = vec![];
    while let Some(n) = node.parent() {
        if matches!(n.kind(), "module_declaration" | "architecture_definition") {
            break;
        }
        if one(s, n, node, &mut out, numbers).is_none() {
            out.push(Gate::Unsupported);
        }
        node = n;
    }
    out.reverse();
    out
}
