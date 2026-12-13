//! Static checks at a single instance boundary. All actuals are evaluated
//! in the caller. Only a resolved formal can introduce a child binding.

use hdl_types::key;
pub use hdl_types::Values;
use lsp_types::Range;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone)]
pub struct Actual {
    pub name: Option<String>,
    pub slot: usize,
    pub range: Range,
    pub expression: String,
}

pub struct Formal {
    pub name: String,
    pub range: Range,
    pub ty: String,
    pub direction: &'static str,
    pub default: Option<String>,
}

#[derive(Default)]
pub struct Contract {
    pub vhdl: bool,
    pub parameters: Vec<Formal>,
    pub ports: Vec<Formal>,
    pub aliases: BTreeMap<String, String>,
    pub constants: BTreeMap<String, hdl_types::Constant>,
    pub functions: BTreeMap<String, hdl_types::sv::Function>,
}

#[derive(Default)]
pub struct Call {
    pub vhdl: bool,
    pub parameters: Vec<Actual>,
    pub ports: Vec<Actual>,
    pub incomplete: bool,
}

pub struct Issue {
    pub code: &'static str,
    pub range: Range,
    pub message: String,
    pub uncertain: bool,
}

#[derive(Default)]
pub struct Check {
    pub issues: Vec<Issue>,
    pub values: Option<Values>,
}

impl Check {
    pub fn issue(&mut self, code: &'static str, range: Range, message: String) {
        self.issues.push(Issue {
            code,
            range,
            message,
            uncertain: false,
        });
    }
    pub fn unknown(&mut self, range: Range, message: String) {
        self.issues.push(Issue {
            code: "unverified",
            range,
            message,
            uncertain: true,
        });
    }
    fn bind<'a>(
        &mut self,
        formals: &[Formal],
        actuals: &'a [Actual],
        vhdl: bool,
        param: bool,
    ) -> BTreeMap<String, &'a Actual> {
        let mut bound = BTreeMap::new();
        let mut available = BTreeSet::new();
        for f in formals {
            if !available.insert(key(&f.name, vhdl)) {
                self.unknown(
                    actuals.first().map_or(Range::default(), |a| a.range),
                    format!("Ambiguous formal {}", f.name),
                );
                return bound;
            }
        }
        let mut named = false;
        for a in actuals {
            let name = if let Some(n) = &a.name {
                named = true;
                key(n, vhdl)
            } else {
                if named {
                    self.issue(
                        "mapping-order",
                        a.range,
                        "Positional association after named association".into(),
                    );
                    continue;
                }
                formals
                    .get(a.slot)
                    .map_or_else(|| format!("#{}", a.slot + 1), |f| key(&f.name, vhdl))
            };
            let label = if param { "parameter/generic" } else { "port" };
            if !available.contains(&name) {
                self.issue(
                    if param {
                        "unknown-parameter"
                    } else {
                        "unknown-port"
                    },
                    a.range,
                    format!("Unknown {label} {name}"),
                );
            } else if bound.insert(name.clone(), a).is_some() {
                self.issue(
                    if param {
                        "duplicate-parameter"
                    } else {
                        "duplicate-port"
                    },
                    a.range,
                    format!("Duplicate {label} {name}"),
                );
            }
        }
        bound
    }

    /// Use the same name, slot and duplicate rules for interface and trace queries.
    pub fn port_bindings<'a>(
        &mut self,
        decl: &Contract,
        call: &'a Call,
    ) -> BTreeMap<String, &'a Actual> {
        self.bind(&decl.ports, &call.ports, decl.vhdl, false)
    }

    pub fn compare_width(
        &mut self,
        range: Range,
        name: &str,
        expected: Option<i64>,
        actual: Option<i64>,
    ) {
        match (expected, actual) {
            (Some(e), Some(a)) if e != a => self.issue(
                "width",
                range,
                format!("{name} expects {e} bits, found {a}"),
            ),
            (Some(_), Some(_)) => (),
            _ => self.unknown(range, format!("Cannot determine width of {name}")),
        }
    }

    pub fn compare_direction(&mut self, range: Range, name: &str, expected: &str, actual: &str) {
        if [actual, expected].contains(&"unknown") {
            self.unknown(range, format!("Cannot determine direction of {name}"));
        } else if actual != expected {
            self.issue(
                "direction",
                range,
                format!("{name} expects {expected}, found {actual}"),
            );
        }
    }
}

impl Contract {
    pub fn locals(&self, env: &mut Values) {
        env.aliases.extend(self.aliases.clone());
        env.sv.functions.extend(self.functions.clone());
        env.resolve_constants(&self.constants);
    }
    pub fn defaults(&self) -> Values {
        let mut env = Values {
            vhdl: self.vhdl,
            ..Values::default()
        };
        self.locals(&mut env);
        for p in &self.parameters {
            if let Some(expr) = &p.default {
                env.bind(key(&p.name, self.vhdl), &p.ty, expr, None);
            }
        }
        self.locals(&mut env);
        env
    }
}

fn is_open(a: &Actual, vhdl: bool) -> bool {
    a.expression.is_empty() || (vhdl && a.expression.eq_ignore_ascii_case("open"))
}

fn integer_type(f: &Formal) -> bool {
    matches!(
        f.ty.to_ascii_lowercase().as_str(),
        "integer" | "positive" | "natural" | "int" | "int unsigned" | "integer unsigned"
    )
}

impl Call {
    pub fn check(
        &self,
        site: Range,
        parent: Option<&Contract>,
        caller: &Values,
        signals: &[(String, String)],
        component: Option<&Contract>,
        target: &Contract,
    ) -> Check {
        let mut check = Check::default();
        if self.incomplete {
            check.unknown(site, "Conditional, wildcard or incomplete mapping".into());
            return check;
        }
        let decl = component.unwrap_or(target);
        let folded = decl.vhdl;
        let normalize = |name: &str| key(name, folded);
        if self.ports.iter().chain(&self.parameters).any(|a| {
            a.name
                .as_ref()
                .is_some_and(|n| folded && (n.contains('(') || n.contains('.')))
        }) {
            check.unknown(site, "Composite formal requires elaboration".into());
            return check;
        }
        let params = check.bind(&decl.parameters, &self.parameters, folded, true);
        let ports = check.port_bindings(decl, self);
        let mut env = Values {
            vhdl: decl.vhdl,
            ..Values::default()
        };
        decl.locals(&mut env);
        for p in &decl.parameters {
            let name = normalize(&p.name);
            let a = params.get(&name).filter(|a| !is_open(a, self.vhdl));
            let range = a.map_or(site, |a| a.range);
            let bound = if let Some(a) = a {
                env.bind(name.clone(), &p.ty, &a.expression, Some(caller))
            } else if let Some(default) = &p.default {
                env.bind(name.clone(), &p.ty, default, None)
            } else {
                check.issue(
                    "missing-parameter",
                    range,
                    format!("Missing required parameter/generic {}", p.name),
                );
                continue;
            };
            if bound {
                let Some(&n) = env.names.get(&name) else {
                    continue;
                };
                let ty = p.ty.to_ascii_lowercase();
                if (ty == "positive" && n <= 0)
                    || (ty == "natural" && n < 0)
                    || matches!(ty.as_str(), "boolean" | "string" | "type")
                {
                    check.issue(
                        "parameter-type",
                        range,
                        format!("{} cannot accept {n} as {}", p.name, p.ty),
                    );
                }
            } else if a.is_some_and(|a| {
                integer_type(p)
                    && ((a.expression.starts_with('"') && a.expression.ends_with('"'))
                        || (self.vhdl
                            && matches!(
                                a.expression.to_ascii_lowercase().as_str(),
                                "true" | "false"
                            )))
            }) {
                check.issue(
                    "parameter-type",
                    range,
                    format!("{} requires an integer", p.name),
                );
            } else if a.is_some() || integer_type(p) {
                check.unknown(
                    range,
                    format!("Cannot evaluate parameter/generic {}", p.name),
                );
            }
        }
        let mut target_env = Values {
            vhdl: target.vhdl,
            ..Values::default()
        };
        if component.is_some() {
            let mut unmatched: BTreeMap<_, _> =
                target.parameters.iter().map(|p| (&p.name, p)).collect();
            for p in &decl.parameters {
                let Some(real) = unmatched.remove(&p.name) else {
                    check.issue(
                        "unknown-parameter",
                        p.range,
                        format!("No RTL parameter matching generic {}", p.name),
                    );
                    continue;
                };
                if (integer_type(p) && matches!(real.ty.as_str(), "type" | "string"))
                    || (integer_type(real) && p.ty.eq_ignore_ascii_case("string"))
                {
                    check.issue(
                        "parameter-type",
                        p.range,
                        format!("{} maps {} to {}", p.name, p.ty, real.ty),
                    );
                }
                if let Some(n) = env.names.get(&normalize(&p.name)) {
                    target_env.names.insert(real.name.clone(), *n);
                } else {
                    target_env.names.remove(&real.name);
                }
            }
            for p in &target.parameters {
                if !unmatched.contains_key(&p.name) {
                    continue;
                }
                if let Some(expr) = &p.default {
                    target_env.bind(p.name.clone(), &p.ty, expr, None);
                } else {
                    check.issue(
                        "missing-parameter",
                        site,
                        format!("No generic for required RTL parameter {}", p.name),
                    );
                }
            }
        }
        if component.is_some() {
            target.locals(&mut target_env);
        } else {
            target.locals(&mut env);
        }
        let resolved = if component.is_some() {
            &target_env
        } else {
            &env
        };
        let mut inputs: BTreeMap<_, _> = signals
            .iter()
            .map(|(name, ty)| (key(name, self.vhdl), (ty.as_str(), "signal")))
            .collect();
        if let Some(parent) = parent {
            for f in &parent.ports {
                inputs.insert(key(&f.name, self.vhdl), (&f.ty, f.direction));
            }
        }
        let vars = inputs
            .iter()
            .filter_map(|(k, (ty, _))| caller.layout(ty).map(|l| (k.clone(), l)))
            .collect();
        let mut unmatched: BTreeMap<_, _> = target.ports.iter().map(|p| (&p.name, p)).collect();
        for p in &decl.ports {
            let Some(real) = unmatched.remove(&p.name) else {
                check.issue(
                    "unknown-port",
                    p.range,
                    format!("No RTL port matching component port {}", p.name),
                );
                continue;
            };
            let expected = resolved.width(&real.ty);
            if component.is_some() {
                check.compare_direction(p.range, &p.name, real.direction, p.direction);
                check.compare_width(p.range, &p.name, expected, env.width(&p.ty));
            }
            let a = ports.get(&normalize(&p.name));
            let Some(a) = a.filter(|a| !is_open(a, self.vhdl)) else {
                if matches!(p.direction, "in" | "inout") && p.default.is_none() {
                    check.issue(
                        "missing-port",
                        a.map_or(site, |a| a.range),
                        format!("Unconnected input {}", p.name),
                    );
                }
                continue;
            };
            let actual = inputs.get(&key(&a.expression, self.vhdl));
            let literal = caller.literal_width(&a.expression);
            if matches!(real.direction, "out" | "inout")
                && (literal.is_some()
                    || caller.eval(&a.expression).is_some()
                    || actual.is_some_and(|(_, d)| *d == "in"))
            {
                check.issue(
                    "direction",
                    a.range,
                    format!("{} needs a writable connection", p.name),
                );
            }
            if real.direction == "unknown" {
                check.unknown(a.range, format!("Unknown direction of {}", p.name));
            }
            check.compare_width(
                a.range,
                &p.name,
                expected,
                actual
                    .and_then(|(ty, _)| caller.width(ty))
                    .or(literal)
                    .or_else(|| {
                        caller
                            .infer(&a.expression, &vars)
                            .filter(|l| l.unpacked.is_empty())
                            .map(|l| l.bits)
                    }),
            );
        }
        for p in unmatched.values() {
            check.issue(
                "missing-port",
                site,
                format!("Component lacks RTL port {}", p.name),
            );
        }
        if !check
            .issues
            .iter()
            .any(|issue| issue.code.contains("parameter") || issue.code == "mapping-order")
        {
            check.values = Some(if component.is_some() { target_env } else { env });
        }
        check
    }
}
