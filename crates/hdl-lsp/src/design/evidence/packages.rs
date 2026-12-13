use super::*;
use hdl_tools::evidence::Capture;

impl Comparison {
    pub(super) fn packages(&mut self, r: &Report, tool: Tool, c: &Capture) {
        self.units(r, tool, &c.units);
        if c.detail_error.is_some() {
            self.limitations.insert("detailExportFailed", 1);
            self.skipped += 1;
        }
        if tool == Tool::Ghdl {
            self.vhdl_interfaces(r, c);
        } else {
            self.bsc_schedules(r, c);
        }
    }

    fn vhdl_interfaces(&mut self, r: &Report, c: &Capture) {
        let mut entities = BTreeMap::new();
        for e in &c.entities {
            entities
                .entry((&e.file, e.library.clone(), e.name.clone()))
                .and_modify(|v| *v = None)
                .or_insert(Some(e));
        }
        for (id, n) in r
            .hierarchy
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| n.kind == "entity")
        {
            let u = &r.input.sources[n.source];
            let key = (
                &u.path,
                u.library_name().to_ascii_lowercase(),
                n.name.to_ascii_lowercase(),
            );
            let Some(Some(e)) = entities.remove(&key) else {
                self.record("entityInterface", json!(key), json!(id), Value::Null, None);
                continue;
            };
            let Some(contract) = r.interfaces.trace.contracts.get(&id) else {
                self.record(
                    "entityInterface",
                    json!(key),
                    Value::Null,
                    json!(true),
                    None,
                );
                continue;
            };
            for (kind, formals) in [("generic", &contract.parameters), ("port", &contract.ports)] {
                let external: Vec<_> = e.formals.iter().filter(|f| f.kind == kind).collect();
                for i in 0..formals.len().max(external.len()) {
                    let k = json!([e.library, e.name, i]);
                    let (Some(local), Some(f)) = (formals.get(i), external.get(i)) else {
                        self.record(
                            kind,
                            k,
                            json!(formals.get(i).map(|f| &f.name)),
                            json!(external.get(i).map(|f| &f.name)),
                            r.input.issues.is_empty().then_some(false),
                        );
                        continue;
                    };
                    let name = local.name.to_ascii_lowercase();
                    let ty = local
                        .ty
                        .split(['(', ' ', '\t', '\n'])
                        .next()
                        .unwrap_or("")
                        .to_ascii_lowercase();
                    let mode = if kind == "generic" || local.direction == "unknown" {
                        "in"
                    } else {
                        local.direction
                    };
                    let exported_mode =
                        f.mode
                            .as_deref()
                            .map(|m| if m == "buffer" { "out" } else { m });
                    let default = local
                        .default
                        .as_ref()
                        .and_then(|s| s.trim().parse::<i64>().ok());
                    let equal = if name != f.name
                        || exported_mode.is_some_and(|m| m != mode)
                        || f.ty.as_ref().is_some_and(|t| *t != ty && !ty.contains('.'))
                        || default.zip(f.default).is_some_and(|(a, b)| a != b)
                    {
                        Some(false)
                    } else if exported_mode.is_none()
                        || f.ty.as_ref() != Some(&ty)
                        || (f.default.is_some() && default.is_none())
                    {
                        None
                    } else {
                        Some(true)
                    };
                    self.record(
                        kind,
                        k,
                        json!([name, ty, mode, default]),
                        json!([f.name, f.ty, exported_mode, f.default]),
                        equal,
                    );
                }
            }
        }
    }
    fn bsc_schedules(&mut self, r: &Report, c: &Capture) {
        let mut modules = BTreeMap::new();
        for (id, n) in r
            .hierarchy
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| n.kind == "module" && n.exported)
        {
            modules
                .entry(&n.name)
                .and_modify(|v| *v = None)
                .or_insert(Some((id, n)));
        }
        let mut declarations = BTreeMap::new();
        for s in &r.semantics.symbols {
            if matches!(s.kind.as_str(), "method" | "rule") {
                declarations
                    .entry((s.scope, s.kind.as_str(), s.name.as_str()))
                    .and_modify(|v| *v = None)
                    .or_insert(Some(s.id));
            }
        }
        for schedule in &c.schedules {
            let node = modules.remove(&schedule.module).flatten();
            self.record(
                "scheduledModule",
                json!(schedule.module),
                json!(node.map(|(id, _)| id)),
                json!(true),
                node.map(|_| true),
            );
            let scope = node.and_then(|(_, n)| r.semantics.units.get(&(n.source, n.range.start)));
            for (kind, name) in &schedule.entries {
                // BSC may inline a child or rename a rule. An unmatched schedule name
                // alone cannot disprove a source declaration.
                let symbol = scope
                    .and_then(|s| declarations.get(&(*s, *kind, name.as_str())))
                    .copied()
                    .flatten();
                self.record(
                    kind,
                    json!([schedule.module, name]),
                    json!(symbol),
                    json!(true),
                    symbol.map(|_| true),
                );
            }
        }
        for (name, node) in modules {
            self.record(
                "scheduledModule",
                json!(name),
                json!(node.map(|(id, _)| id)),
                Value::Null,
                None,
            );
        }
    }
}
