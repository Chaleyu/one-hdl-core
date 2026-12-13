//! Adapt language CSTs to the common checker without reparsing or opening
//! extra paths. Indices are scoped to the enclosing design snapshot.
use super::*;
use hdl_bsv::rtl::Pin;
use hdl_core::interface::{Call, Check, Contract, Formal, Values};
use std::collections::BTreeSet;

#[derive(Default)]
pub(super) struct Index {
    baseline: Option<BTreeMap<String, Pair>>,
    contracts: BTreeMap<usize, Contract>,
    signals: BTreeMap<usize, Vec<(String, String)>>,
    components: BTreeMap<(usize, String), Vec<Contract>>,
    calls: BTreeMap<usize, Call>,
    rtl_modules: BTreeSet<usize>,
    tables: BTreeMap<usize, Vec<Pin>>,
    pub bvi: BTreeMap<usize, Vec<(String, Range)>>,
    pub hashes: Vec<String>,
    pub dirty: BTreeSet<usize>,
}

#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub interface_status: &'static str,
    interface_checks: Vec<Checked>,
    interface_diagnostics: Vec<Finding>,
    bsv_rtl: Vec<Link>,
    bsv_rtl_baseline: BTreeMap<String, Pair>,
}

#[derive(Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Pair {
    bsv_path: String,
    bsv_digest: String,
    rtl_path: String,
    rtl_digest: String,
}

#[derive(Serialize)]
struct Checked {
    edge: usize,
    status: &'static str,
}

#[derive(Serialize)]
struct Finding {
    edge: Option<usize>,
    source: usize,
    range: Range,
    code: &'static str,
    severity: &'static str,
    message: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Link {
    bsv: usize,
    candidates: Vec<usize>,
    rtl: Option<usize>,
    status: &'static str,
    bsv_digest: String,
    rtl_digest: Option<String>,
}

impl Summary {
    fn record(&mut self, edge: Option<usize>, source: usize, check: Check) -> &'static str {
        let status = if check.issues.is_empty() {
            "matched"
        } else if check.issues.iter().all(|i| i.uncertain) {
            "partial"
        } else {
            "mismatch"
        };
        for item in check.issues {
            self.interface_diagnostics.push(Finding {
                edge,
                source,
                range: item.range,
                code: item.code,
                severity: if item.uncertain {
                    "information"
                } else {
                    "warning"
                },
                message: item.message,
            });
        }
        if let Some(edge) = edge {
            self.interface_checks.push(Checked { edge, status });
        }
        status
    }

    pub(super) fn detail(&self, g: &Hierarchy, id: usize) -> String {
        let mut labels = vec![];
        for link in &self.bsv_rtl {
            if link.bsv == id || link.rtl == Some(id) {
                labels.push(format!("BSC RTL {}", link.status));
            }
        }
        if let Some(f) = self
            .interface_diagnostics
            .iter()
            .filter(|d| {
                d.edge.is_some_and(|i| {
                    let e = &g.edges[i];
                    e.from == Some(id) || e.child() == Some(id)
                })
            })
            .min_by_key(|f| f.severity != "warning")
        {
            labels.push(f.message.clone());
        } else if self.interface_checks.iter().any(|c| {
            let e = &g.edges[c.edge];
            e.from == Some(id) || e.child() == Some(id)
        }) {
            labels.push("Interfaces matched".into());
        }
        if labels.is_empty() {
            String::new()
        } else {
            format!(" · {}", labels.join(" · "))
        }
    }
}

fn direction(s: Option<&str>) -> &'static str {
    match s {
        Some("input" | "in") => "in",
        Some("output" | "out" | "buffer") => "out",
        Some("inout") => "inout",
        _ => "unknown",
    }
}

fn entity(e: &hdl_vhdl::Entity) -> Contract {
    let field = |f: &hdl_vhdl::Interface| Formal {
        name: f.name.clone(),
        range: f.selection,
        ty: f.data_type.clone(),
        direction: direction(f.mode.as_deref()),
        default: f.default_expression.clone(),
    };
    Contract {
        vhdl: true,
        parameters: e.generics.iter().map(field).collect(),
        ports: e.ports.iter().map(field).collect(),
    }
}

impl Index {
    pub fn banner(&mut self, id: usize, text: &str, count: usize) {
        if count == 1 {
            if let Some(pins) = hdl_bsv::rtl::port_table(text) {
                self.tables.insert(id, pins);
            }
        }
    }

    pub fn sv(&mut self, id: usize, m: &hdl_verilog::Module) {
        self.rtl_modules.insert(id);
        if m.conditional_header || m.has_errors {
            return;
        }
        let mut c = Contract::default();
        for p in &m.port_details {
            let ty = if p.unpacked_dimensions.is_empty() {
                format!(
                    "{}{}",
                    p.data_type.as_deref().unwrap_or(""),
                    p.packed_dimensions.concat()
                )
            } else {
                "?".into()
            };
            c.ports.push(Formal {
                name: p.name.clone(),
                range: p.selection,
                ty,
                direction: direction(p.direction.as_deref()),
                default: None,
            });
        }
        for p in &m.parameter_details {
            c.parameters.push(Formal {
                name: p.name.clone(),
                range: p.selection,
                ty: p.data_type.clone().unwrap_or_default(),
                direction: "parameter",
                default: p.default_expression.clone(),
            });
        }
        self.contracts.insert(id, c);
        self.signals.insert(id, m.locals.signals.clone());
    }

    pub fn sv_call(&mut self, id: usize, i: &hdl_verilog::Instance, bad: bool) {
        self.calls.insert(
            id,
            Call {
                vhdl: false,
                parameters: i.parameter_bindings.actuals.clone(),
                ports: i.port_bindings.actuals.clone(),
                incomplete: bad || i.port_bindings.incomplete || i.parameter_bindings.incomplete,
            },
        );
    }

    pub fn entity(&mut self, id: usize, e: &hdl_vhdl::Entity) {
        self.contracts.insert(id, entity(e));
    }

    pub fn architecture(&mut self, id: usize, a: &hdl_vhdl::Architecture, v: &Vhdl) {
        for (_, e) in v.declarations.iter().filter(|(r, _)| *r == a.selection) {
            self.components
                .entry((id, e.name.to_ascii_lowercase()))
                .or_default()
                .push(entity(e));
        }
        self.signals.insert(
            id,
            v.signals
                .iter()
                .filter(|(r, ..)| *r == a.selection)
                .map(|(_, s, ty)| (s.clone(), ty.clone()))
                .collect(),
        );
    }

    pub fn component(&mut self, id: usize, i: &hdl_vhdl::ComponentCall) {
        self.calls.insert(
            id,
            Call {
                vhdl: true,
                parameters: i.parameters.clone(),
                ports: i.ports.clone(),
                incomplete: false,
            },
        );
    }

    // Baseline paths are opaque strings for comparison. They are never opened.
    pub fn load_baseline(&mut self, root: &Path, disk: &mut Sha256) -> io::Result<()> {
        use std::io::Read;
        let path = root.join("bsv-rtl.lock.json");
        let meta = match path.symlink_metadata() {
            Ok(meta) => meta,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e),
        };
        if !meta.is_file() || meta.len() > MAX_FILE as u64 {
            return Err(invalid("Invalid BSV RTL baseline file"));
        }
        let mut bytes = vec![];
        std::fs::File::open(path)?
            .take(MAX_FILE as u64 + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() > MAX_FILE {
            return Err(invalid("Oversized BSV RTL baseline"));
        }
        self.baseline =
            Some(serde_json::from_slice(&bytes).map_err(|_| invalid("Invalid bsv-rtl.lock.json"))?);
        disk.update(b"bsv-rtl.lock.json");
        disk.update(Sha256::digest(bytes));
        Ok(())
    }

    fn links(
        &self,
        g: &Hierarchy,
        input: &ProjectInput,
        summary: &mut Summary,
    ) -> io::Result<BTreeSet<usize>> {
        let mut by_name = BTreeMap::<_, Vec<_>>::new();
        for (id, n) in g
            .nodes
            .iter()
            .enumerate()
            .filter(|(i, n)| n.kind == "module" && (n.exported || self.rtl_modules.contains(i)))
        {
            by_name.entry(&n.name).or_default().push(id);
        }
        let mut linked = BTreeSet::new();
        let mut remaining = 100_000usize;
        for ids in by_name.values() {
            let (exports, candidates): (Vec<_>, Vec<_>) =
                ids.iter().copied().partition(|&id| g.nodes[id].exported);
            for &bsv in &exports {
                remaining = remaining
                    .checked_sub(candidates.len())
                    .ok_or_else(|| invalid("Too many BSV RTL candidates"))?;
                let n = &g.nodes[bsv];
                let rtl = match candidates.as_slice() {
                    [id] if exports.len() == 1 => Some(*id),
                    _ => None,
                };
                let status = if exports.len() > 1 || candidates.len() > 1 {
                    "ambiguous"
                } else if let Some(id) = rtl {
                    let node = &g.nodes[id];
                    if self.dirty.contains(&n.source) || self.dirty.contains(&node.source) {
                        "modified"
                    } else if let (Some(table), Some(c)) =
                        (self.tables.get(&node.source), self.contracts.get(&id))
                    {
                        linked.insert(id);
                        let mut check = Check::default();
                        let mut ports: BTreeMap<_, _> =
                            c.ports.iter().map(|p| (&p.name, p)).collect();
                        let defaults = c.defaults();
                        for pin in table {
                            if let Some(p) = ports.remove(&pin.name) {
                                check.compare_direction(
                                    p.range,
                                    &p.name,
                                    pin.direction,
                                    p.direction,
                                );
                                check.compare_width(
                                    p.range,
                                    &p.name,
                                    Some(pin.bits),
                                    defaults.width(&p.ty),
                                );
                            } else {
                                check.issue(
                                    "bsc-port",
                                    node.selection,
                                    format!("Missing or repeated BSC pin {}", pin.name),
                                );
                            }
                        }
                        for pin in ports.values() {
                            check.issue(
                                "bsc-port",
                                pin.range,
                                format!("{} absent from BSC port table", pin.name),
                            );
                        }
                        let pair = Pair {
                            bsv_path: input.sources[n.source].path.clone(),
                            bsv_digest: self.hashes[n.source].clone(),
                            rtl_path: input.sources[node.source].path.clone(),
                            rtl_digest: self.hashes[node.source].clone(),
                        };
                        let stale = self
                            .baseline
                            .as_ref()
                            .is_some_and(|b| b.get(&n.name) != Some(&pair));
                        if check.issues.is_empty() {
                            summary.bsv_rtl_baseline.insert(n.name.clone(), pair);
                        }
                        if stale {
                            check.issue(
                                "bsc-stale",
                                node.selection,
                                format!("{} does not match bsv-rtl.lock.json", n.name),
                            );
                        }
                        let result = summary.record(None, node.source, check);
                        if stale {
                            "stale"
                        } else {
                            result
                        }
                    } else {
                        "unverified"
                    }
                } else {
                    "missing"
                };
                if !matches!(status, "matched" | "mismatch" | "partial" | "stale") {
                    let mut check = Check::default();
                    check.unknown(n.selection, format!("BSC RTL {}: {status}", n.name));
                    summary.record(None, n.source, check);
                }
                summary.bsv_rtl.push(Link {
                    bsv,
                    candidates: candidates.clone(),
                    rtl,
                    status,
                    bsv_digest: self.hashes[n.source].clone(),
                    rtl_digest: rtl.map(|id| self.hashes[g.nodes[id].source].clone()),
                });
            }
        }
        if let Some(baseline) = &self.baseline {
            for name in baseline.keys() {
                if !by_name
                    .get(name)
                    .is_some_and(|v| v.iter().any(|id| g.nodes[*id].exported))
                {
                    return Err(invalid(&format!(
                        "No synthesized module {name} for bsv-rtl.lock.json"
                    )));
                }
            }
        }
        Ok(linked)
    }

    pub fn finish(self, g: &Hierarchy, input: &ProjectInput) -> io::Result<Summary> {
        let mut summary = Summary::default();
        let linked = self.links(g, input, &mut summary)?;
        let mut owners = BTreeMap::new();
        for e in &g.edges {
            if e.kind == "implementation" {
                for &id in &e.candidates {
                    owners.insert(id, e.from.unwrap());
                }
            }
        }
        // Collapse the architecture body into its entity for parameter flow.
        // Wait for all parents before checking a shared child. Keep only values
        // that agree across instances. Cycles retain no inherited assumptions.
        let owner = |id: usize| *owners.get(&id).unwrap_or(&id);
        let mut pending = vec![0usize; g.nodes.len()];
        let mut outgoing = vec![vec![]; g.nodes.len()];
        let mut order = vec![];
        for (i, e) in g.edges.iter().enumerate() {
            if !matches!(e.kind, "component" | "instance" | "bvi" | "entity") {
                continue;
            }
            if let Some(child) = e.child() {
                pending[owner(child)] += 1;
                outgoing[owner(e.from.unwrap())].push(i);
            } else if e.kind != "entity" {
                let mut check = Check::default();
                check.unknown(e.range, format!("{} target {}", e.state, e.target));
                summary.record(Some(i), e.source, check);
            }
        }
        let mut ready: Vec<_> = pending
            .iter()
            .enumerate()
            .filter_map(|(id, n)| (*n == 0).then_some(id))
            .collect();
        let mut values = BTreeMap::new();
        for id in &ready {
            if let Some(c) = self.contracts.get(id) {
                values.insert(*id, c.defaults());
            }
        }
        while let Some(id) = ready.pop() {
            for i in outgoing[id].drain(..) {
                let dest = owner(g.edges[i].child().unwrap());
                pending[dest] -= 1;
                if pending[dest] == 0 {
                    ready.push(dest);
                }
                order.push(i);
            }
        }
        order.extend(outgoing.into_iter().flatten());
        let mut budget = 1_000_000usize;
        for i in order {
            let e = &g.edges[i];
            let child = owner(e.child().unwrap());
            let report = e.cross_language || linked.contains(&child);
            let mut check = Check::default();
            let Some(target) = self.contracts.get(&child) else {
                if !report {
                    continue;
                }
                check.unknown(
                    e.range,
                    format!("No usable RTL or entity interface for {}", e.target),
                );
                summary.record(Some(i), e.source, check);
                continue;
            };
            let from = e.from.unwrap();
            let parent = self.contracts.get(&owner(from));
            let empty = Values {
                vhdl: g.nodes[from].kind == "architecture",
                ..Values::default()
            };
            let caller = values
                .get(&owner(from))
                .filter(|_| pending[owner(from)] == 0)
                .unwrap_or(&empty);
            let components = self
                .components
                .get(&(from, e.target.to_ascii_lowercase()))
                .map_or(&[][..], Vec::as_slice);
            let signals = self.signals.get(&from).map_or(&[][..], Vec::as_slice);
            budget = budget
                .checked_sub(
                    target.ports.len()
                        + target.parameters.len()
                        + signals.len()
                        + components
                            .first()
                            .map_or(0, |c| c.parameters.len() + c.ports.len())
                        + parent.map_or(0, |c| c.ports.len() + c.parameters.len()),
                )
                .ok_or_else(|| invalid("Too many interface comparisons"))?;
            if let Some(pins) = self.bvi.get(&i) {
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
                if pins.is_empty() || pins.len() != target.ports.len() {
                    check.unknown(
                        e.range,
                        "Only explicit BVI clock/reset pins can be verified".into(),
                    );
                }
            } else if let Some(call) = self.calls.get(&i) {
                if components.len() > 1 {
                    check.unknown(e.range, "Ambiguous component declaration".into());
                } else {
                    check =
                        call.check(e.range, parent, caller, signals, components.first(), target);
                }
            }
            let env = check.values.take().unwrap_or_else(|| Values {
                vhdl: target.vhdl,
                ..Values::default()
            });
            values
                .entry(child)
                .and_modify(|existing| existing.names.retain(|k, v| env.names.get(k) == Some(v)))
                .or_insert(env);
            if report {
                summary.record(Some(i), e.source, check);
            }
        }
        summary.interface_checks.sort_by_key(|c| c.edge);
        summary.interface_status = if summary
            .interface_diagnostics
            .iter()
            .any(|f| f.severity == "warning")
        {
            "mismatch"
        } else if !summary.interface_diagnostics.is_empty()
            || !input.issues.is_empty()
            || input.sources.is_empty()
        {
            "partial"
        } else if summary.interface_checks.is_empty() && summary.bsv_rtl.is_empty() {
            "none"
        } else {
            "matched"
        };
        Ok(summary)
    }
}
