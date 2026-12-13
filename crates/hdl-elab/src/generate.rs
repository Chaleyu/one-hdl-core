//! Evaluate a path of nested generate constructs, with a single shared work limit.
use super::{eval, key, sv::Constants, Env};

#[derive(Debug)]
pub enum Gate {
    Test(String, bool),
    Label(String),
    For {
        label: String,
        variable: String,
        initial: String,
        condition: String,
        next: String,
    },
    Unsupported,
}

#[derive(Clone, Default)]
pub struct Branch {
    pub suffix: String,
    pub path: String,
    pub bindings: Env,
}

pub fn branches(
    gates: &[Gate],
    scope: &Env,
    vhdl: bool,
    budget: &mut usize,
) -> Result<Vec<Branch>, &'static str> {
    branches_with(gates, scope, vhdl, budget, &Constants::default())
}

pub fn branches_with(
    gates: &[Gate],
    scope: &Env,
    vhdl: bool,
    budget: &mut usize,
    constants: &Constants,
) -> Result<Vec<Branch>, &'static str> {
    let mut paths = vec![Branch::default()];
    for gate in gates {
        let mut out = Vec::new();
        for mut p in paths {
            *budget = budget.checked_sub(1).ok_or("generate budget exhausted")?;
            let mut env = p.bindings.clone();
            let value = |s: &str, e: &Env, test: bool| {
                if vhdl {
                    let mut names = scope.clone();
                    names.extend(e.clone());
                    return eval(s, &names, true).ok_or("unknown generate expression");
                }
                constants
                    .generate(s, scope, e, test)
                    .ok_or("unknown generate expression")
            };
            match gate {
                Gate::Unsupported => return Err("unsupported generate construct"),
                Gate::Label(name) => {
                    p.path.push_str(name);
                    p.path.push('.');
                }
                Gate::Test(expr, expected) => {
                    if (value(expr, &env, true)? != 0) != *expected {
                        continue;
                    }
                }
                Gate::For {
                    label,
                    variable,
                    initial,
                    condition,
                    next,
                } => {
                    let var = key(variable, vhdl);
                    let mut n = value(initial, &env, false)?;
                    let mut seen = std::collections::BTreeSet::new();
                    loop {
                        env.insert(var.clone(), n);
                        if value(condition, &env, true)? == 0 {
                            break;
                        }
                        if !seen.insert(n) {
                            return Err("non-progressing generate loop");
                        }
                        if out.len() >= 4096 {
                            return Err("generate expansion limit");
                        }
                        *budget = budget.checked_sub(1).ok_or("generate budget exhausted")?;
                        let mut bindings = p.bindings.clone();
                        bindings.insert(var.clone(), n);
                        out.push(Branch {
                            suffix: String::new(),
                            path: format!("{}{label}[{n}].", p.path),
                            bindings,
                        });
                        n = value(next, &env, false)?;
                    }
                    continue;
                }
            }
            out.push(p);
        }
        paths = out;
    }
    Ok(paths)
}

/// Expand declared array ranges in source order. An unknown bound never
/// degrades into a fictitious scalar instance.
pub fn arrays(
    paths: Vec<Branch>,
    dims: &[String],
    names: &Env,
    constants: &Constants,
    budget: &mut usize,
) -> Result<Vec<Branch>, &'static str> {
    if dims.len() > 8 {
        return Err("instance array rank limit");
    }
    let mut paths = paths;
    for dim in dims {
        let (left, right) = dim
            .strip_prefix('[')
            .and_then(|s| s.strip_suffix(']'))
            .and_then(|s| s.split_once(':'))
            .ok_or("unsupported instance array dimension")?;
        let mut out = Vec::new();
        for branch in paths {
            let bound = |expr: &str| {
                constants
                    .generate(expr, names, &branch.bindings, false)
                    .ok_or("unknown instance array bound")
            };
            let (a, b) = (bound(left)?, bound(right)?);
            let count = a
                .abs_diff(b)
                .checked_add(1)
                .filter(|n| *n <= 4096)
                .ok_or("instance array expansion limit")? as usize;
            if out.len() + count > 4096 {
                return Err("instance array expansion limit");
            }
            *budget = budget
                .checked_sub(count)
                .ok_or("generate budget exhausted")?;
            for offset in 0..count as i64 {
                let i = if a <= b { a + offset } else { a - offset };
                let mut item = branch.clone();
                item.suffix.push_str(&format!("[{i}]"));
                out.push(item);
            }
        }
        paths = out;
    }
    Ok(paths)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn loops() {
        let make = |next: &str| Gate::For {
            label: "g".into(),
            variable: "i".into(),
            initial: "0".into(),
            condition: "i<4".into(),
            next: next.into(),
        };
        let paths = branches(
            &[make("i+1"), Gate::Test("i%2".into(), true)],
            &Env::new(),
            false,
            &mut 100,
        )
        .unwrap();
        assert_eq!(paths[1].path, "g[3].");
        assert!(branches(&[make("i")], &Env::new(), false, &mut 10).is_err());
        assert!(branches(&[make("i+1")], &Env::new(), false, &mut 2).is_err());
    }

    #[test]
    fn ranked_arrays_are_bounded() {
        let run = |dims: &[&str], budget: usize| {
            arrays(
                vec![Branch::default()],
                &dims.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
                &Env::new(),
                &Constants::default(),
                &mut budget.clone(),
            )
        };
        let v = run(&["[2:1]", "[-1:1]"], 10).unwrap();
        assert_eq!(v.len(), 6);
        assert_eq!(v[0].suffix, "[2][-1]");
        assert_eq!(v[5].suffix, "[1][1]");
        assert!(run(&["[2048:1]", "[0:2]"], 10000).is_err());
        assert!(run(&["[M:0]"], 10).is_err());
        assert!(run(&["[3:0]"], 3).is_err());
    }
}
