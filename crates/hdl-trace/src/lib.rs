//! Directed, snapshot-local signal graph. Connectivity is independent of the
//! caller's choice of UI or compiler. Every edge points from driver to load.
mod build;

use hdl_core::interface::{Call, Contract};
use hdl_types::Layout;
use lsp_types::{Position, Range};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

#[derive(Serialize)]
pub struct Instance {
    pub path: String,
    pub node: usize,
    pub edge: Option<usize>,
    pub values: hdl_elab::Env,
    #[serde(rename = "specializationId")]
    pub specialization_id: usize,
    #[serde(skip)]
    pub constants: std::sync::Arc<hdl_elab::sv::Constants>,
    #[serde(skip)]
    pub array_element: bool,
    pub types: BTreeMap<String, Layout>,
    #[serde(rename = "typeIds")]
    pub type_ids: BTreeMap<String, hdl_types::TypeId>,
    // A generate label is not an instance. Use the actual elaboration parent.
    #[serde(skip)]
    pub parent: Option<usize>,
    #[serde(skip)]
    pub architecture: Option<usize>,
}

#[derive(Default)]
pub struct Wiring {
    pub contracts: BTreeMap<usize, Contract>,
    pub calls: BTreeMap<usize, Call>,
    pub sites: BTreeMap<usize, Position>,
    pub unresolved: Vec<(usize, usize)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Direction {
    Both,
    Drivers,
    Loads,
}

#[derive(Clone, Copy)]
pub struct Limits {
    pub max_depth: usize,
    pub max_links: usize,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            max_depth: 24,
            max_links: 500,
        }
    }
}
impl Limits {
    pub fn validate(self) -> Result<(), &'static str> {
        if !(1..=128).contains(&self.max_depth) || !(1..=4096).contains(&self.max_links) {
            return Err("Expected maxDepth 1..128 and maxLinks 1..4096");
        }
        Ok(())
    }
}

#[derive(Clone, Serialize)]
pub struct Signal {
    pub path: String,
    pub instance: usize,
    pub symbol: Option<usize>,
    pub source: usize,
    pub range: Range,
    pub direction: &'static str,
    pub bits: Option<i64>,
}

#[derive(Clone, Serialize)]
pub struct Link {
    pub from: String,
    pub to: String,
    pub kind: &'static str,
    pub source: usize,
    pub range: Range,
}

#[derive(Clone, Serialize)]
pub struct Stop {
    pub path: String,
    pub reason: &'static str,
    pub source: usize,
    pub range: Range,
    pub direction: Direction,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Trace {
    pub signal: String,
    pub direction: Direction,
    pub nodes: Vec<Signal>,
    pub links: Vec<Link>,
    pub drivers: Vec<String>,
    pub loads: Vec<String>,
    pub stops: Vec<Stop>,
    pub truncated: bool,
    pub cycle_detected: bool,
    pub multiple_drivers: Vec<String>,
    // An independent compiler can check only neighborhoods actually expanded.
    #[serde(skip)]
    pub expanded_inputs: BTreeSet<String>,
    #[serde(skip)]
    pub expanded_outputs: BTreeSet<String>,
}

struct Edge {
    from: usize,
    to: usize,
    kind: &'static str,
    source: usize,
    range: Range,
}

#[derive(Default)]
struct Vertex {
    incoming: Vec<usize>,
    outgoing: Vec<usize>,
    stops: Vec<Stop>,
}

#[derive(Default)]
pub struct Graph {
    nodes: Vec<Signal>,
    vertices: Vec<Vertex>,
    edges: Vec<Edge>,
    paths: BTreeMap<String, Option<usize>>,
}

impl Graph {
    fn add(&mut self, signal: Signal) -> usize {
        let id = self.nodes.len();
        self.paths
            .entry(signal.path.clone())
            .and_modify(|entry| *entry = None)
            .or_insert(Some(id));
        self.nodes.push(signal);
        self.vertices.push(Vertex::default());
        id
    }
    fn link(&mut self, from: usize, to: usize, kind: &'static str, source: usize, range: Range) {
        let id = self.edges.len();
        self.edges.push(Edge {
            from,
            to,
            kind,
            source,
            range,
        });
        self.vertices[from].outgoing.push(id);
        self.vertices[to].incoming.push(id);
    }
    fn stop(
        &mut self,
        id: usize,
        direction: Direction,
        reason: &'static str,
        source: usize,
        range: Range,
    ) {
        self.vertices[id].stops.push(Stop {
            path: self.nodes[id].path.clone(),
            reason,
            source,
            range,
            direction,
        });
    }

    /// Run two independent breadth-first searches. Following an incoming
    /// connection must never turn around and visit an unrelated load.
    pub fn trace(
        &self,
        signal: &str,
        direction: Direction,
        limits: Limits,
    ) -> Result<Trace, &'static str> {
        limits.validate()?;
        let start = self
            .paths
            .get(signal)
            .ok_or("Unknown signal path")?
            .ok_or("Ambiguous signal path")?;
        let mut visited = [BTreeSet::new(), BTreeSet::new()];
        let mut expanded = [BTreeSet::new(), BTreeSet::new()];
        let mut queue = VecDeque::new();
        for (i, dir) in [Direction::Drivers, Direction::Loads]
            .into_iter()
            .enumerate()
        {
            if direction == Direction::Both || direction == dir {
                visited[i].insert(start);
                queue.push_back((start, i, 0));
            }
        }
        let mut found = BTreeSet::new();
        let mut truncated = false;
        let mut stops = BTreeMap::new();
        while let Some((node, side, depth)) = queue.pop_front() {
            let v = &self.vertices[node];
            let (dir, edges) = if side == 0 {
                (Direction::Drivers, &v.incoming)
            } else {
                (Direction::Loads, &v.outgoing)
            };
            for (i, stop) in v.stops.iter().enumerate() {
                if stop.direction == dir || stop.direction == Direction::Both {
                    if stops.len() >= limits.max_links {
                        truncated = true;
                        break;
                    }
                    stops.insert((node, i), stop.clone());
                }
            }
            if depth == limits.max_depth {
                truncated |= !edges.is_empty();
                continue;
            }
            let mut complete = true;
            for &id in edges {
                let edge = &self.edges[id];
                let next = if side == 0 { edge.from } else { edge.to };
                if found.len() >= limits.max_links && !found.contains(&id) {
                    truncated = true;
                    complete = false;
                    break;
                }
                found.insert(id);
                if visited[side].insert(next) {
                    queue.push_back((next, side, depth + 1));
                }
            }
            if complete {
                expanded[side].insert(self.nodes[node].path.clone());
            }
        }
        let ids: BTreeSet<_> = visited[0].union(&visited[1]).copied().collect();
        let mut links = vec![];
        let mut incoming = BTreeMap::new();
        let mut outgoing = BTreeMap::<usize, Vec<usize>>::new();
        for id in found {
            let e = &self.edges[id];
            *incoming.entry(e.to).or_insert(0usize) += 1;
            outgoing.entry(e.from).or_default().push(e.to);
            links.push(Link {
                from: self.nodes[e.from].path.clone(),
                to: self.nodes[e.to].path.clone(),
                kind: e.kind,
                source: e.source,
                range: e.range,
            });
        }
        // Topological elimination distinguishes feedback from reconvergent fanout.
        let mut ready: Vec<_> = ids
            .iter()
            .copied()
            .filter(|i| !incoming.contains_key(i))
            .collect();
        let mut remaining = ids.len();
        while let Some(id) = ready.pop() {
            remaining -= 1;
            for next in outgoing.get(&id).into_iter().flatten() {
                let degree = incoming.get_mut(next).unwrap();
                *degree -= 1;
                if *degree == 0 {
                    ready.push(*next);
                }
            }
        }
        let names = |set: &BTreeSet<usize>| {
            set.iter()
                .filter(|&&i| i != start)
                .map(|&i| self.nodes[i].path.clone())
                .collect()
        };
        let [expanded_inputs, expanded_outputs] = expanded;
        Ok(Trace {
            signal: signal.into(),
            direction,
            links,
            stops: stops.into_values().collect(),
            nodes: ids.iter().map(|&i| self.nodes[i].clone()).collect(),
            drivers: names(&visited[0]),
            loads: names(&visited[1]),
            cycle_detected: remaining > 0,
            truncated,
            multiple_drivers: ids
                .iter()
                .filter(|&&i| self.vertices[i].incoming.len() > 1)
                .map(|&i| self.nodes[i].path.clone())
                .collect(),
            expanded_inputs,
            expanded_outputs,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture(edges: &[(usize, usize)]) -> Graph {
        let mut g = Graph::default();
        for name in ["src", "a", "b", "dst"] {
            g.add(Signal {
                path: name.into(),
                instance: 0,
                symbol: None,
                source: 0,
                range: Range::default(),
                direction: "internal",
                bits: Some(1),
            });
        }
        for &(from, to) in edges {
            g.link(from, to, "assign", 0, Range::default());
        }
        g
    }

    #[test]
    fn independent_directions_do_not_turn_at_fanout() {
        let g = fixture(&[(0, 1), (0, 2), (1, 3), (2, 3)]);
        let trace = g.trace("a", Direction::Both, Limits::default()).unwrap();
        assert_eq!(trace.drivers, ["src"]);
        assert_eq!(trace.loads, ["dst"]);
        assert_eq!(trace.links.len(), 2);
        let all = g.trace("src", Direction::Loads, Limits::default()).unwrap();
        assert_eq!(all.links.len(), 4);
        assert_eq!(all.multiple_drivers, ["dst"]);
        assert!(!all.cycle_detected);
    }

    #[test]
    fn cycles_are_distinct_from_limits() {
        let g = fixture(&[(0, 1), (1, 2), (2, 1), (2, 3)]);
        let all = g.trace("a", Direction::Both, Limits::default()).unwrap();
        assert!(all.cycle_detected && !all.truncated);
        assert_eq!(all.links.len(), 4);
        let shallow = g
            .trace(
                "src",
                Direction::Loads,
                Limits {
                    max_depth: 1,
                    max_links: 5,
                },
            )
            .unwrap();
        assert!(shallow.truncated && !shallow.cycle_detected);
        assert!(!shallow.expanded_outputs.contains("a"));
        let cut = g
            .trace(
                "b",
                Direction::Loads,
                Limits {
                    max_depth: 10,
                    max_links: 1,
                },
            )
            .unwrap();
        assert!(cut.truncated && !cut.expanded_outputs.contains("b"));
    }

    #[test]
    fn reject_ambiguous_paths_and_invalid_limits() {
        let mut g = fixture(&[]);
        g.add(g.nodes[0].clone());
        assert!(g.trace("src", Direction::Both, Limits::default()).is_err());
        assert!(g
            .trace(
                "a",
                Direction::Both,
                Limits {
                    max_depth: 0,
                    max_links: 1
                }
            )
            .is_err());
    }
}
