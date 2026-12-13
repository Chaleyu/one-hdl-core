//! Adapt language CSTs to the common checker without reparsing or opening
//! extra paths. Indices are scoped to the enclosing design snapshot.
mod instances;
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
    sites: BTreeMap<usize, Position>,
    calls: BTreeMap<usize, Call>,
    arrays: BTreeMap<usize, Vec<String>>,
    rtl_modules: BTreeSet<usize>,
    tables: BTreeMap<usize, Vec<Pin>>,
    pub bvi: BTreeMap<usize, Vec<(String, Range)>>,
    pub hashes: Vec<String>,
    pub dirty: BTreeSet<usize>,
}

#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    #[serde(skip)]
    pub(super) trace: hdl_trace::Wiring,
    pub(super) elaboration: instances::Elaboration,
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
    path: String,
    edge: usize,
    status: &'static str,
}

#[derive(Serialize)]
struct Finding {
    path: String,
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
        self.at("", edge, source, check)
    }
    fn at(&mut self, path: &str, edge: Option<usize>, source: usize, check: Check) -> &'static str {
        let status = if check.issues.is_empty() {
            "matched"
        } else if check.issues.iter().all(|i| i.uncertain) {
            "partial"
        } else {
            "mismatch"
        };
        for item in check.issues {
            self.interface_diagnostics.push(Finding {
                path: path.into(),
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
            self.interface_checks.push(Checked {
                edge,
                status,
                path: path.into(),
            });
        }
        status
    }

    pub(super) fn detail(&self, g: &Hierarchy, id: usize) -> String {
        let mut labels: Vec<_> = self.elaboration.detail(id).into_iter().collect();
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
        ..Contract::default()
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
                format!(
                    "{}{} @ {}",
                    p.data_type.as_deref().unwrap_or("logic"),
                    p.packed_dimensions.concat(),
                    p.unpacked_dimensions.concat()
                )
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
        if !i.dimensions.is_empty() {
            self.arrays.insert(id, i.dimensions.clone());
        }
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

    pub fn direct(&mut self, id: usize, i: &hdl_vhdl::Instance) {
        self.sites.insert(id, i.selection.start);
        self.calls.insert(
            id,
            Call {
                vhdl: true,
                parameters: i.actual_generics.clone(),
                ports: i.actual_ports.clone(),
                incomplete: false,
            },
        );
    }
    pub fn component(&mut self, id: usize, i: &hdl_vhdl::ComponentCall) {
        self.sites.insert(id, i.label_range.start);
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

    pub fn finish(
        mut self,
        g: &Hierarchy,
        input: &ProjectInput,
        model: &mut hdl_semantic::Model,
    ) -> io::Result<Summary> {
        let mut summary = Summary::default();
        self.elaborate(g, input, model, &mut summary)?;
        summary.interface_checks.sort_by_key(|c| c.edge);
        summary.interface_status = if summary
            .interface_diagnostics
            .iter()
            .any(|f| f.severity == "warning")
        {
            "mismatch"
        } else if !summary.interface_diagnostics.is_empty()
            || !summary.elaboration.issues.is_empty()
            || !input.issues.is_empty()
            || input.sources.is_empty()
        {
            "partial"
        } else if summary.interface_checks.is_empty() && summary.bsv_rtl.is_empty() {
            "none"
        } else {
            "matched"
        };
        summary.trace.calls = self.calls;
        summary.trace.contracts = self.contracts;
        summary.trace.sites = self.sites;
        Ok(summary)
    }
}
