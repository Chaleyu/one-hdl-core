//! Expand per invocation. Structural edges remain stable for M16 consumers.
use super::*;
use hdl_elab::{
    generate::{arrays, branches_with},
    specialization::Specializations,
};
use hdl_semantic::Model;
use hdl_trace::Instance;
use hdl_types::key;

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::design) struct Elaboration {
    pub instances: Vec<Instance>,
    pub issues: Vec<String>,
    type_catalog: Vec<hdl_types::Layout>,
    #[serde(skip)]
    registry: hdl_types::TypeTable,
    type_diagnostics: Vec<Conversion>,
}
#[derive(Serialize)]
struct Conversion {
    path: String,
    source: usize,
    range: Range,
    code: &'static str,
    expected: i64,
    actual: i64,
}

struct Task {
    parent: Option<usize>,
    node: usize,
    edge: Option<usize>,
    path: String,
    env: Values,
    ancestors: Vec<usize>,
    architecture: Option<usize>,
}

fn bvi(target: &Contract, pins: &[(String, Range)], range: Range) -> Check {
    let mut check = Check::default();
    let defaults = target.defaults();
    let mut ports: BTreeMap<_, _> = target.ports.iter().map(|p| (&p.name, p)).collect();
    for (pin, r) in pins {
        if let Some(p) = ports.remove(pin) {
            check.compare_direction(*r, pin, "in", p.direction);
            check.compare_width(*r, pin, Some(1), defaults.width(&p.ty));
        } else {
            check.issue(
                "unknown-port",
                *r,
                format!("Unknown BVI clock/reset pin {pin}"),
            );
        }
    }
    if pins.is_empty() || !ports.is_empty() {
        check.unknown(
            range,
            "Only explicit BVI clock/reset pins can be verified".into(),
        );
    }
    check.values = Some(defaults);
    check
}

impl Elaboration {
    pub(super) fn detail(&self, id: usize) -> Option<String> {
        let mut items = self.instances.iter().filter(|i| i.node == id);
        let first = items.next()?;
        let count = 1 + items.count();
        if count > 1 {
            return Some(format!("{count} instances"));
        }
        let params = first
            .values
            .iter()
            .take(4)
            .map(|(k, n)| format!("{k}={n}"))
            .collect::<Vec<_>>();
        (!params.is_empty()).then(|| params.join(", "))
    }
    fn describe(
        &mut self,
        t: &Task,
        idx: &Index,
        model: &Model,
        scopes: &[Option<usize>],
        specialization_id: usize,
        constants: std::sync::Arc<hdl_elab::sv::Constants>,
    ) {
        let mut types = BTreeMap::new();
        if let Some(c) = idx.contracts.get(&t.node) {
            for p in &c.ports {
                if let Some(l) = t.env.layout(&p.ty) {
                    types.insert(key(&p.name, c.vhdl), l);
                }
            }
            for k in c
                .constants
                .keys()
                .chain(c.parameters.iter().map(|p| &p.name))
            {
                if !t.env.contains(&key(k, c.vhdl)) {
                    self.issues
                        .push(format!("{}: unresolved or cyclic constant {k}", t.path));
                }
            }
        }
        for id in [Some(t.node), t.architecture].into_iter().flatten() {
            let Some(scope) = scopes[id].map(|s| &model.scopes[s]) else {
                continue;
            };
            for (name, ty) in &scope.facts.signals {
                if let Some(l) = t.env.layout(ty) {
                    types.insert(name.clone(), l);
                }
            }
            for (lhs, rhs, range) in &scope.facts.assignments {
                let (Some(a), Some(b)) = (t.env.infer(lhs, &types), t.env.infer(rhs, &types))
                else {
                    continue;
                };
                let code = if a.unpacked != b.unpacked {
                    "array-shape"
                } else if a.bits < b.bits {
                    "truncation"
                } else if a.bits > b.bits {
                    "extension"
                } else if a.signed != b.signed {
                    "signedness"
                } else {
                    continue;
                };
                self.type_diagnostics.push(Conversion {
                    path: t.path.clone(),
                    source: scope.source,
                    range: *range,
                    code,
                    expected: a.bits,
                    actual: b.bits,
                });
            }
        }
        self.instances.push(Instance {
            node: t.node,
            parent: t.parent,
            architecture: t.architecture,
            path: t.path.clone(),
            edge: t.edge,
            values: t.env.names.clone(),
            specialization_id,
            constants,
            array_element: t.edge.is_some_and(|e| idx.arrays.contains_key(&e)),
            type_ids: types
                .iter()
                .map(|(name, layout)| (name.clone(), self.registry.intern(layout)))
                .collect(),
            types,
        });
    }
}

impl Index {
    pub(super) fn elaborate(
        &mut self,
        g: &Hierarchy,
        input: &ProjectInput,
        model: &mut Model,
        summary: &mut Summary,
    ) -> io::Result<()> {
        let scopes: Vec<_> = g
            .nodes
            .iter()
            .map(|n| model.units.get(&(n.source, n.range.start)).copied())
            .collect();
        let mut owners = BTreeMap::new();
        let mut bodies = BTreeMap::new();
        let mut lexical = BTreeMap::new();
        for e in &g.edges {
            if e.kind == "implementation" {
                let entity = e.from.unwrap();
                bodies.insert(entity, &e.candidates);
                for &id in &e.candidates {
                    owners.insert(id, entity);
                    if let (Some(a), Some(b)) = (scopes[id], scopes[entity]) {
                        lexical.insert(a, b);
                    }
                }
            }
        }
        model.resolve(&lexical).map_err(invalid)?;
        for (&id, c) in &mut self.contracts {
            if let Some(scope) = scopes[id] {
                let s = &model.scopes[scope];
                c.functions.extend(s.facts.functions.clone());
                for x in [s.parent, Some(scope)].into_iter().flatten() {
                    c.aliases.extend(model.scopes[x].facts.aliases.clone());
                    c.constants.extend(model.scopes[x].facts.constants.clone());
                }
            }
        }
        let linked = self.links(g, input, summary)?;
        let mut outgoing = vec![vec![]; g.nodes.len()];
        for (i, e) in g.edges.iter().enumerate() {
            if let Some(from) = e
                .from
                .filter(|_| !matches!(e.kind, "implementation" | "import"))
            {
                outgoing[from].push(i);
            }
        }
        let mut work = Vec::new();
        let mut roots = if g.top_candidates.len() == 1 {
            vec![]
        } else {
            g.roots.clone()
        };
        // BVI declarations also need checking when a generated Verilog
        // module shadows the Bluespec constructor in a configured top.
        for (id, node) in g.nodes.iter().enumerate() {
            if node.exported && g.roots.contains(&id) && !roots.contains(&id) {
                roots.push(id);
            }
        }
        for top in &g.top_candidates {
            if !roots.contains(top) {
                roots.push(*top);
            }
        }
        for &id in roots.iter().rev() {
            work.push(Task {
                node: id,
                parent: None,
                edge: None,
                path: g.nodes[id].name.clone(),
                env: self
                    .contracts
                    .get(&id)
                    .map(Contract::defaults)
                    .unwrap_or_default(),
                ancestors: vec![],
                architecture: None,
            });
        }
        if work.is_empty() && input.top.is_none() {
            // A parameterized module may be its own only incoming edge.
            // Keep mutual cycles without a configured root unresolved.
            let external: BTreeSet<_> = g
                .edges
                .iter()
                .filter_map(|e| {
                    let to = e.child()?;
                    (e.from != Some(to)).then_some(to)
                })
                .collect();
            for id in (0..g.nodes.len()).rev() {
                if external.contains(&id)
                    || !outgoing[id].iter().any(|&e| g.edges[e].child() == Some(id))
                {
                    continue;
                }
                let Some(c) = self.contracts.get(&id).filter(|c| !c.parameters.is_empty()) else {
                    continue;
                };
                work.push(Task {
                    node: id,
                    parent: None,
                    edge: None,
                    path: g.nodes[id].name.clone(),
                    env: c.defaults(),
                    ancestors: vec![],
                    architecture: None,
                });
            }
        }
        if work.is_empty() && !g.cycles.is_empty() {
            summary
                .elaboration
                .issues
                .push("No acyclic root for elaboration".into());
        }
        let mut specializations = Specializations::default();
        let mut budget = 1_000_000usize;
        let mut generate_budget = 32768;
        while let Some(mut t) = work.pop() {
            if summary.elaboration.instances.len() + work.len() >= 16384 {
                summary
                    .elaboration
                    .issues
                    .push("Instance count limit".into());
                break;
            }
            if t.ancestors.len() >= 64 || t.path.len() > 2048 {
                summary
                    .elaboration
                    .issues
                    .push(format!("Instance depth or path limit at {}", t.path));
                continue;
            }
            if let Some(scope) = scopes[t.node] {
                let f = &model.scopes[scope].facts;
                budget = budget
                    .checked_sub(f.assignments.len() + f.signals.len() + f.aliases.len())
                    .ok_or_else(|| invalid("Type analysis limit"))?;
            }
            if t.architecture.is_none() {
                if let Some(ids) = bodies.get(&t.node) {
                    if let [id] = ids.as_slice() {
                        t.architecture = Some(*id);
                    } else if ids.len() > 1 {
                        summary
                            .elaboration
                            .issues
                            .push(format!("{}: ambiguous architecture", t.path));
                    }
                }
            }
            let from = t.architecture.unwrap_or(t.node);
            if let Some(s) = t.architecture.and_then(|id| scopes[id]) {
                for k in model.scopes[s].facts.apply(&mut t.env) {
                    summary
                        .elaboration
                        .issues
                        .push(format!("{}: unresolved or cyclic constant {k}", t.path));
                }
            }
            let (spec, constants) =
                specializations.intern(t.node, t.architecture, &t.env.names, &t.env.sv);
            if t.ancestors.contains(&spec) {
                summary.elaboration.issues.push(format!(
                    "{}: recursive instance with repeated specialization {spec}",
                    t.path
                ));
                continue;
            }
            t.ancestors.push(spec);
            let parent_id = summary.elaboration.instances.len();
            summary
                .elaboration
                .describe(&t, self, model, &scopes, spec, constants);
            let parent = self.contracts.get(&t.node);
            let signals = self.signals.get(&from).map_or(&[][..], Vec::as_slice);
            for &i in outgoing[from].iter().rev() {
                let e = &g.edges[i];
                let start = self.sites.get(&i).copied().unwrap_or(e.range.start);
                let gates = model
                    .gates
                    .get(&(e.source, start))
                    .map_or(&[][..], Vec::as_slice);
                let paths = match branches_with(
                    gates,
                    &t.env.names,
                    t.env.vhdl,
                    &mut generate_budget,
                    &t.env.sv,
                )
                .and_then(|paths| {
                    arrays(
                        paths,
                        self.arrays.get(&i).map_or(&[][..], Vec::as_slice),
                        &t.env.names,
                        &t.env.sv,
                        &mut generate_budget,
                    )
                }) {
                    Ok(paths) => paths,
                    Err(issue) => {
                        summary
                            .elaboration
                            .issues
                            .push(format!("{}.{}: {issue}", t.path, e.target));
                        continue;
                    }
                };
                for branch in paths.into_iter().rev() {
                    let path = format!(
                        "{}.{}{}{}",
                        t.path,
                        branch.path,
                        e.instance.as_deref().unwrap_or(&e.target),
                        branch.suffix
                    );
                    if path.len() > 2048 {
                        summary
                            .elaboration
                            .issues
                            .push(format!("Instance path limit under {}", t.path));
                        continue;
                    }
                    if work.len() >= 16384 {
                        return Err(invalid("Instance expansion limit"));
                    }
                    let Some(dest) = e.child() else {
                        summary.trace.unresolved.push((parent_id, i));
                        let mut check = Check::default();
                        check.unknown(e.range, format!("{} target {}", e.state, e.target));
                        summary.at(&path, Some(i), e.source, check);
                        continue;
                    };
                    let child = owners.get(&dest).copied().unwrap_or(dest);
                    let report = e.cross_language || linked.contains(&child);
                    let target = self.contracts.get(&child);
                    let components = self
                        .components
                        .get(&(from, e.target.to_ascii_lowercase()))
                        .map_or(&[][..], Vec::as_slice);
                    let cost = 1
                        + signals.len()
                        + t.env.names.len()
                        + t.env.sv.functions.len()
                        + target.map_or(0, |c| {
                            c.ports.len() + c.parameters.len() + c.constants.len()
                        })
                        + components
                            .first()
                            .map_or(0, |c| c.ports.len() + c.parameters.len())
                        + parent.map_or(0, |c| c.ports.len());
                    budget = budget
                        .checked_sub(cost)
                        .ok_or_else(|| invalid("Too many instance comparisons"))?;
                    let mut caller = t.env.clone();
                    for name in branch.bindings.keys() {
                        caller.sv.vectors.remove(name);
                    }
                    caller.names.extend(branch.bindings);
                    let mut check = Check::default();
                    if let Some(target) = target {
                        if let Some(pins) = self.bvi.get(&i) {
                            check = bvi(target, pins, e.range);
                        } else if let Some(call) = self.calls.get(&i) {
                            if components.len() > 1 {
                                check.unknown(e.range, "Ambiguous component declaration".into());
                            } else {
                                check = call.check(
                                    e.range,
                                    parent,
                                    &caller,
                                    signals,
                                    components.first(),
                                    target,
                                );
                            }
                        }
                    } else if report {
                        check.unknown(
                            e.range,
                            format!("No usable RTL or entity interface for {}", e.target),
                        );
                    }
                    let env = check.values.take().unwrap_or_else(|| Values {
                        vhdl: target.is_some_and(|c| c.vhdl),
                        ..Values::default()
                    });
                    // Charge retained packed data against the shared expansion
                    // budget before queueing thousands of specialized copies.
                    let words: usize = env
                        .sv
                        .vectors
                        .values()
                        .map(|v| v.width().div_ceil(64))
                        .sum();
                    budget = budget
                        .checked_sub(words)
                        .ok_or_else(|| invalid("Packed instance value limit"))?;
                    if report {
                        summary.at(&path, Some(i), e.source, check);
                    }
                    work.push(Task {
                        node: child,
                        parent: Some(parent_id),
                        edge: Some(i),
                        path,
                        env,
                        ancestors: t.ancestors.clone(),
                        architecture: (child != dest).then_some(dest),
                    });
                }
            }
        }
        summary.elaboration.type_catalog =
            std::mem::take(&mut summary.elaboration.registry).into_layouts();
        Ok(())
    }
}
