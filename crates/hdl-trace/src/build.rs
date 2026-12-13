//! Adapt the existing elaboration, port contracts and active CST facts without
//! re-reading files or flattening distinct instances of the same definition.
use super::*;
use hdl_core::interface::Check;
use hdl_elab::{generate::branches_with, key};
use hdl_project::hierarchy::Hierarchy;
use hdl_semantic::Model;

type Result<T> = std::result::Result<T, &'static str>;

struct Builder<'a> {
    graph: Graph,
    model: &'a Model,
    instances: &'a [Instance],
    hierarchy: &'a Hierarchy,
    wiring: &'a Wiring,
    symbols: Vec<BTreeMap<String, Option<usize>>>,
    nested: Vec<Vec<usize>>,
    locals: Vec<BTreeMap<String, Option<usize>>>,
    budget: usize,
    generate: usize,
}

impl Wiring {
    pub fn graph(
        &self,
        hierarchy: &Hierarchy,
        instances: &[Instance],
        model: &Model,
    ) -> Result<Graph> {
        let mut b = Builder {
            graph: Graph::default(),
            model,
            instances,
            hierarchy,
            wiring: self,
            symbols: vec![BTreeMap::new(); model.scopes.len()],
            nested: vec![vec![]; model.scopes.len()],
            locals: vec![BTreeMap::new(); instances.len()],
            budget: 1_000_000,
            generate: 32768,
        };
        for s in &model.symbols {
            let scope = &model.scopes[s.scope];
            b.symbols[s.scope]
                .entry(key(&s.name, scope.language == "vhdl"))
                .and_modify(|entry| *entry = None)
                .or_insert(Some(s.id));
        }
        let mut owners = vec![None; model.scopes.len()];
        for (i, s) in model.scopes.iter().enumerate() {
            owners[i] = match s.kind.as_str() {
                "module" | "entity" | "architecture" | "interface" => Some(i),
                "generate" | "block" => s.parent.and_then(|id| owners[id]),
                _ => None,
            };
            if let Some(owner) = owners[i] {
                if !s.facts.drives.is_empty() {
                    b.nested[owner].push(i);
                }
            }
        }
        for i in 0..instances.len() {
            b.declare(i)?;
        }
        for (i, inst) in instances.iter().enumerate() {
            for n in [Some(inst.node), inst.architecture].into_iter().flatten() {
                if let Some(scope) = b.scope(n) {
                    for j in 0..b.nested[scope].len() {
                        b.assignments(i, b.nested[scope][j])?;
                    }
                }
            }
            if let (Some(parent), Some(edge)) = (inst.parent, inst.edge) {
                b.ports(parent, edge, Some(i))?;
            }
        }
        for &(parent, edge) in &self.unresolved {
            b.ports(parent, edge, None)?;
        }
        Ok(b.graph)
    }
}

impl Builder<'_> {
    fn spend(&mut self, n: usize) -> Result<()> {
        self.budget = self
            .budget
            .checked_sub(n)
            .ok_or("Signal graph work limit")?;
        Ok(())
    }
    fn scope(&self, node: usize) -> Option<usize> {
        let n = &self.hierarchy.nodes[node];
        self.model.units.get(&(n.source, n.range.start)).copied()
    }
    fn declare(&mut self, i: usize) -> Result<()> {
        let inst = &self.instances[i];
        let Some(contract) = self.wiring.contracts.get(&inst.node) else {
            return Ok(());
        };
        let mut ports = BTreeMap::new();
        for p in &contract.ports {
            ports
                .entry(key(&p.name, contract.vhdl))
                .and_modify(|e| *e = None)
                .or_insert(Some(p));
        }
        for node in [Some(inst.node), inst.architecture].into_iter().flatten() {
            let Some(scope) = self.scope(node) else {
                continue;
            };
            let source = self.hierarchy.nodes[node].source;
            self.spend(self.symbols[scope].len())?;
            let symbols = self.symbols[scope].clone();
            for (name, symbol) in &symbols {
                let Some(id) = *symbol else {
                    continue;
                };
                let s = &self.model.symbols[id];
                if !matches!(s.kind.as_str(), "signal" | "port") {
                    continue;
                }
                let direction = if node == inst.node {
                    match ports.remove(name) {
                        Some(Some(p)) => p.direction,
                        Some(None) => continue,
                        None if s.kind == "port" => "unknown",
                        _ => "internal",
                    }
                } else {
                    "internal"
                };
                self.add(
                    i,
                    Signal {
                        path: format!("{}.{}", inst.path, name),
                        instance: i,
                        symbol: Some(id),
                        direction,
                        source,
                        range: s.range,
                        bits: inst.types.get(name).map(|l| l.bits),
                    },
                )?;
            }
        }
        // A non-ANSI header may have a port contract but no separate symbol.
        for (name, port) in ports {
            let Some(p) = port else {
                continue;
            };
            if let Some(scope) = self.scope(inst.node) {
                if self.symbols[scope].contains_key(&name) {
                    continue;
                }
            }
            self.add(
                i,
                Signal {
                    path: format!("{}.{}", inst.path, name),
                    instance: i,
                    symbol: None,
                    direction: p.direction,
                    source: self.hierarchy.nodes[inst.node].source,
                    range: p.range,
                    bits: inst.types.get(&name).map(|l| l.bits),
                },
            )?;
        }
        Ok(())
    }
    fn add(&mut self, i: usize, signal: Signal) -> Result<()> {
        self.spend(1 + signal.path.len() / 32)?;
        if signal.path.len() > 4096 || self.graph.nodes.len() >= 100_000 {
            return Err("Signal node limit");
        }
        let name = signal.path[self.instances[i].path.len() + 1..].to_owned();
        let id = self.graph.add(signal);
        self.locals[i]
            .entry(name)
            .and_modify(|entry| *entry = None)
            .or_insert(Some(id));
        Ok(())
    }

    fn lookup(&self, i: usize, scope: Option<usize>, expr: &str) -> Option<usize> {
        let inst = &self.instances[i];
        let name = key(expr.trim(), self.wiring.contracts.get(&inst.node)?.vhdl);
        let id = self.locals[i].get(&name).copied().flatten()?;
        let mut at = scope;
        while let Some(s) = at {
            let owner = &self.model.scopes[s];
            if matches!(
                owner.kind.as_str(),
                "module" | "interface" | "entity" | "architecture"
            ) {
                break;
            }
            if self.symbols[s].contains_key(&name) {
                return None;
            }
            at = owner.parent;
        }
        // Duplicate instance paths can never identify a unique physical signal.
        let signal = &self.graph.nodes[id];
        (self.graph.paths.get(&signal.path) == Some(&Some(id))).then_some(id)
    }

    // Token matching only attaches an explanation to an opaque boundary.
    // It never creates an edge, even when just one token looks like a net.
    fn opaque(
        &mut self,
        i: usize,
        scope: Option<usize>,
        text: &str,
        site: (usize, Range),
        reason: &'static str,
    ) -> Result<()> {
        self.spend(1 + text.len() / 8)?;
        let mut seen = BTreeSet::new();
        for token in text
            .split(|c: char| !c.is_alphanumeric() && c != '_' && c != '$')
            .filter(|t| !t.is_empty())
        {
            if let Some(id) = self.lookup(i, scope, token) {
                if seen.insert(id) {
                    self.graph.stop(id, Direction::Both, reason, site.0, site.1);
                }
            }
        }
        Ok(())
    }

    fn assignments(&mut self, i: usize, scope: usize) -> Result<()> {
        let inst = &self.instances[i];
        let s = &self.model.scopes[scope];
        for drive in &s.facts.drives {
            self.spend(1)?;
            let (lhs, rhs, _) = &s.facts.assignments[drive.assignment];
            let site = (s.source, drive.range);
            let active = branches_with(
                &drive.gates,
                &inst.values,
                s.language == "vhdl",
                &mut self.generate,
                &inst.constants,
            );
            if active.as_ref().is_ok_and(Vec::is_empty) {
                continue;
            }
            let a = self.lookup(i, Some(scope), lhs);
            let b = self.lookup(i, Some(scope), rhs);
            let reason = match (a, b, active) {
                (_, _, Err(_)) => "unknown-generate",
                _ if !drive.continuous => "procedural-assignment",
                (Some(dst), Some(src), Ok(branches)) => {
                    for _ in branches {
                        self.graph.link(src, dst, "assign", site.0, site.1);
                    }
                    continue;
                }
                _ => "opaque-assignment",
            };
            self.opaque(i, Some(scope), lhs, site, reason)?;
            self.opaque(i, Some(scope), rhs, site, reason)?;
        }
        Ok(())
    }

    fn ports(&mut self, parent: usize, edge: usize, child: Option<usize>) -> Result<()> {
        let e = &self.hierarchy.edges[edge];
        let Some(call) = self.wiring.calls.get(&edge) else {
            return Ok(());
        };
        let pos = self
            .wiring
            .sites
            .get(&edge)
            .copied()
            .unwrap_or(e.range.start);
        let scope = self.model.call_scopes.get(&(e.source, pos)).copied();
        let target = child.and_then(|i| self.wiring.contracts.get(&self.instances[i].node));
        let mut check = Check::default();
        let actuals = target
            .map(|c| check.port_bindings(c, call))
            .unwrap_or_default();
        let reason = if child.is_none() {
            Some("unresolved-instance")
        } else if child.is_some_and(|i| self.instances[i].array_element) {
            Some("instance-array-port")
        } else if target.is_none() || e.kind == "component" {
            Some("unsupported-interface")
        } else if call.incomplete || !check.issues.is_empty() {
            Some("ambiguous-port-map")
        } else {
            None
        };
        if let Some(reason) = reason {
            // A wildcard has no explicit actuals. Indicate why a same-name
            // net could not be followed without assuming an implicit binding.
            if call.incomplete {
                if let Some(c) = target {
                    for p in &c.ports {
                        if let Some(id) = self.lookup(parent, scope, &p.name) {
                            self.graph
                                .stop(id, Direction::Both, reason, e.source, e.range);
                        }
                    }
                }
            }
            for a in &call.ports {
                self.opaque(parent, scope, &a.expression, (e.source, a.range), reason)?;
            }
            if let Some(i) = child {
                for id in self.locals[i].values().flatten() {
                    if self.graph.nodes[*id].direction != "internal" {
                        self.graph
                            .stop(*id, Direction::Both, reason, e.source, e.range);
                    }
                }
            }
            return Ok(());
        }
        let (Some(child), Some(c)) = (child, target) else {
            return Ok(());
        };
        self.spend(c.ports.len())?;
        for port in &c.ports {
            let name = key(&port.name, c.vhdl);
            let actual = actuals.get(&name);
            let Some(pin) = self.lookup(child, None, &name) else {
                if let Some(a) = actual {
                    self.opaque(
                        parent,
                        scope,
                        &a.expression,
                        (e.source, a.range),
                        "ambiguous-formal",
                    )?;
                }
                continue;
            };
            let side = match port.direction {
                "in" => Direction::Drivers,
                "out" => Direction::Loads,
                _ => Direction::Both,
            };
            let Some(a) = actual.filter(|a| {
                !a.expression.is_empty()
                    && !(call.vhdl && a.expression.eq_ignore_ascii_case("open"))
            }) else {
                self.graph.stop(
                    pin,
                    side,
                    "open-port",
                    e.source,
                    actual.map_or(e.range, |a| a.range),
                );
                continue;
            };
            let net = self.lookup(parent, scope, &a.expression);
            let reason = match (net, port.direction) {
                (Some(n), "in") => {
                    self.graph.link(n, pin, "port", e.source, a.range);
                    continue;
                }
                (Some(n), "out") => {
                    self.graph.link(pin, n, "port", e.source, a.range);
                    continue;
                }
                (None, _) => "opaque-actual",
                _ => "unknown-direction",
            };
            self.graph.stop(pin, side, reason, e.source, a.range);
            self.opaque(parent, scope, &a.expression, (e.source, a.range), reason)?;
        }
        Ok(())
    }
}
