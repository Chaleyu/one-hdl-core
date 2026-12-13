//! A structural graph, not an elaborated netlist. IDs index the ordered
//! declaration and source arrays in one immutable report.
use crate::{Family, ProjectInput, Unit};
use lsp_types::Range;
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    path::Path,
};

#[derive(Serialize)]
pub struct Node {
    pub source: usize,
    pub kind: &'static str,
    pub name: String,
    pub range: Range,
    pub selection: Range,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    pub exported: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Edge {
    pub source: usize,
    pub from: Option<usize>,
    pub kind: &'static str,
    pub target: String,
    pub library: Option<String>,
    pub architecture: Option<String>,
    pub instance: Option<String>,
    pub range: Range,
    pub state: &'static str,
    pub candidates: Vec<usize>,
    pub cross_language: bool,
}

impl Edge {
    pub fn new(
        source: usize,
        from: Option<usize>,
        kind: &'static str,
        target: String,
        range: Range,
    ) -> Self {
        Self {
            source,
            from,
            kind,
            target,
            range,
            library: None,
            instance: None,
            architecture: None,
            state: "unresolved",
            candidates: vec![],
            cross_language: false,
        }
    }
    pub fn child(&self) -> Option<usize> {
        if self.from.is_some() && self.state == "resolved" && self.kind != "import" {
            self.candidates.first().copied()
        } else {
            None
        }
    }
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hierarchy {
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
    pub roots: Vec<usize>,
    pub top_candidates: Vec<usize>,
    pub cycles: Vec<Vec<usize>>,
    /// Each entry lists the source IDs depended on by that source. Import and
    /// instance dependencies are separate from hierarchy navigation.
    pub file_dependencies: Vec<BTreeSet<usize>>,
}

fn family(u: &Unit) -> Family {
    Family::source(Path::new(&u.path)).expect("validated HDL source")
}

impl Hierarchy {
    pub fn resolve(&mut self, input: &mut ProjectInput) -> io::Result<()> {
        let mut index = BTreeMap::<String, Vec<usize>>::new();
        let mut imports = BTreeSet::new();
        for (i, n) in self.nodes.iter().enumerate() {
            let key = if n.kind == "architecture" {
                n.owner.as_ref().unwrap()
            } else {
                &n.name
            };
            index.entry(key.to_ascii_lowercase()).or_default().push(i);
        }
        for e in &self.edges {
            if e.kind == "import" {
                imports.insert((e.source, e.target.clone()));
            }
        }
        self.file_dependencies = vec![BTreeSet::new(); input.sources.len()];
        let mut probes = 1_000_000usize;
        let mut children = vec![vec![]; self.nodes.len()];
        let mut incoming = BTreeSet::new();
        for e in &mut self.edges {
            let caller = &input.sources[e.source];
            let lang = family(caller);
            let lib = e
                .library
                .as_deref()
                .filter(|l| !l.eq_ignore_ascii_case("work"))
                .unwrap_or(caller.library_name());
            let mut local = vec![];
            for &i in index
                .get(&e.target.to_ascii_lowercase())
                .into_iter()
                .flatten()
            {
                probes = probes
                    .checked_sub(1)
                    .ok_or_else(|| io::Error::other("Too many candidate bindings"))?;
                let n = &self.nodes[i];
                let unit = &input.sources[n.source];
                let target = family(unit);
                let same_lib = unit.library_name().eq_ignore_ascii_case(lib);
                let exact = n.name == e.target;
                let matched = match e.kind {
                    "import" => {
                        n.kind == "package"
                            && lang == target
                            && (if lang == Family::Vhdl {
                                same_lib
                            } else {
                                exact
                            })
                    }
                    "implementation" => n.kind == "architecture" && same_lib,
                    "entity" => {
                        same_lib
                            && match &e.architecture {
                                Some(a) => {
                                    n.kind == "architecture" && n.name.eq_ignore_ascii_case(a)
                                }
                                None => n.kind == "entity",
                            }
                    }
                    "component" => {
                        (n.kind == "entity" && same_lib)
                            || (target == Family::Verilog && n.kind == "module" && exact)
                    }
                    "bvi" => target == Family::Verilog && n.kind == "module" && exact,
                    "constructor" => {
                        target == Family::Bsv
                            && n.kind == "module"
                            && exact
                            && (n.source == e.source
                                || n.owner
                                    .as_ref()
                                    .is_some_and(|pkg| imports.contains(&(e.source, pkg.clone()))))
                    }
                    "instance" => match target {
                        Family::Verilog => matches!(n.kind, "module" | "interface") && exact,
                        Family::Vhdl => n.kind == "entity",
                        Family::Bsv => n.exported && exact,
                    },
                    _ => false,
                };
                if !matched {
                    continue;
                }
                e.candidates.push(i);
                if same_lib && lang == target && lang != Family::Bsv {
                    local.push(i);
                }
            }
            if !local.is_empty() {
                e.candidates = local;
            }
            e.state = match e.candidates.len() {
                0 => "unresolved",
                1 => "resolved",
                _ => "ambiguous",
            };
            if let [id] = e.candidates.as_slice() {
                let target = self.nodes[*id].source;
                e.cross_language = family(&input.sources[target]) != lang;
                if target != e.source {
                    // A separately declared architecture depends on its entity.
                    if e.kind == "implementation" {
                        self.file_dependencies[target].insert(e.source);
                    } else {
                        self.file_dependencies[e.source].insert(target);
                    }
                }
                if e.kind == "entity" && e.architecture.is_some() {
                    // A qualified instance points directly to a named architecture.
                    // Its parent entity should not become an extra inferred root.
                    if let Some(ids) = index.get(&e.target.to_ascii_lowercase()) {
                        incoming.extend(ids.iter().copied().filter(|&i| {
                            self.nodes[i].kind == "entity"
                                && input.sources[self.nodes[i].source]
                                    .library_name()
                                    .eq_ignore_ascii_case(lib)
                        }));
                    }
                }
            }
            if let (Some(from), Some(to)) = (e.from, e.child()) {
                children[from].push(to);
                incoming.insert(to);
            }
        }
        for (i, n) in self.nodes.iter().enumerate() {
            if !matches!(n.kind, "entity" | "module") {
                continue;
            }
            if !incoming.contains(&i) {
                self.roots.push(i);
            }
            if input.top.as_ref().is_some_and(|t| {
                *t == n.name || n.kind == "entity" && t.eq_ignore_ascii_case(&n.name)
            }) {
                self.top_candidates.push(i);
            }
        }
        if input.top.is_some() && self.top_candidates.len() != 1 {
            input.issues.push(format!(
                "Configured top has {} candidates",
                self.top_candidates.len()
            ));
        }
        self.cycles = cycles(&children);
        Ok(())
    }
}

// Explicit stack keeps deep hierarchies and recursive instantiations finite.
fn cycles(adj: &[Vec<usize>]) -> Vec<Vec<usize>> {
    let mut state = vec![0; adj.len()];
    let mut found = vec![];
    let mut budget = 65536;
    for start in 0..adj.len() {
        if state[start] != 0 {
            continue;
        }
        let mut stack = vec![(start, 0)];
        state[start] = 1;
        while let Some((id, next)) = stack.last_mut() {
            let Some(&child) = adj[*id].get(*next) else {
                state[*id] = 2;
                stack.pop();
                continue;
            };
            *next += 1;
            match state[child] {
                0 => {
                    state[child] = 1;
                    stack.push((child, 0));
                }
                1 => {
                    let mut witness = vec![child];
                    for &(n, _) in stack.iter().rev() {
                        if budget == 0 {
                            return found;
                        }
                        budget -= 1;
                        witness.push(n);
                        if n == child {
                            break;
                        }
                    }
                    witness.reverse();
                    found.push(witness);
                }
                _ => (),
            }
        }
    }
    found
}
