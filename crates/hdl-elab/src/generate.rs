//! Evaluate a path of nested generate constructs, with a single shared work limit.
use super::{eval, key, Env};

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

#[derive(Default)]
pub struct Branch {
    pub path: String,
    pub bindings: Env,
}

pub fn branches(
    gates: &[Gate],
    scope: &Env,
    vhdl: bool,
    budget: &mut usize,
) -> Result<Vec<Branch>, &'static str> {
    let mut paths = vec![Branch::default()];
    for gate in gates {
        let mut out = Vec::new();
        for mut p in paths {
            *budget = budget.checked_sub(1).ok_or("generate budget exhausted")?;
            let mut env = scope.clone();
            env.extend(p.bindings.clone());
            let value = |s: &str, e: &Env| eval(s, e, vhdl).ok_or("unknown generate expression");
            match gate {
                Gate::Unsupported => return Err("unsupported generate construct"),
                Gate::Label(name) => {
                    p.path.push_str(name);
                    p.path.push('.');
                }
                Gate::Test(expr, expected) => {
                    if (value(expr, &env)? != 0) != *expected {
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
                    let mut n = value(initial, &env)?;
                    let mut seen = std::collections::BTreeSet::new();
                    loop {
                        env.insert(var.clone(), n);
                        if value(condition, &env)? == 0 {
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
                            path: format!("{}{label}[{n}].", p.path),
                            bindings,
                        });
                        n = value(next, &env)?;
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
}
