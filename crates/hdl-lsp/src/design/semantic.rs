//! Explicit semantic queries keep ordinary document requests independent
//! from full-project I/O. Candidate lists never authorize a rename.
use super::*;
use hdl_semantic::{Model, Reference};
use serde_json::{json, Value};
use std::collections::BTreeSet;

pub(super) fn bind(g: &Hierarchy, m: &mut Model) {
    let symbols: BTreeMap<_, _> = m
        .symbols
        .iter()
        .filter(|s| {
            matches!(
                s.kind.as_str(),
                "module" | "entity" | "interface" | "architecture" | "package"
            )
        })
        .map(|s| ((m.scopes[s.scope].source, s.range.start), s.id))
        .collect();
    let mut seen = BTreeSet::new();
    let mut targets = vec![];
    for edge in &g.edges {
        let Some(node) = edge.from.filter(|_| {
            matches!(
                edge.kind,
                "instance" | "entity" | "bvi" | "constructor" | "component"
            )
        }) else {
            continue;
        };
        if !seen.insert((edge.source, edge.range.start)) {
            continue;
        }
        let Some(&scope) = m.units.get(&(edge.source, g.nodes[node].range.start)) else {
            continue;
        };
        let candidates: Vec<_> = edge
            .candidates
            .iter()
            .filter_map(|&id| {
                let n = &g.nodes[id];
                symbols.get(&(n.source, n.selection.start)).copied()
            })
            .collect();
        let state = match candidates.len() {
            0 => "unresolved",
            1 if edge.state == "resolved" => "resolved",
            _ => "ambiguous",
        };
        targets.push(Reference {
            scope,
            name: edge.target.clone(),
            range: edge.range,
            candidates,
            state,
        });
    }
    m.references
        .retain(|r| !seen.contains(&(m.scopes[r.scope].source, r.range.start)));
    m.references.extend(targets);
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Lookup {
    root_uri: Url,
    uri: Url,
    position: Position,
    snapshot_digest: Option<String>,
    target: Option<String>,
    xpr: Option<PathBuf>,
    #[serde(default)]
    defines: Vec<String>,
    #[serde(default)]
    single_unit: bool,
}

impl Backend {
    pub(crate) async fn semantic(&self, q: Lookup) -> Result<Value> {
        let r = self
            .design(Query {
                root_uri: q.root_uri,
                target: q.target,
                xpr: q.xpr,
                defines: q.defines,
                single_unit: q.single_unit,
            })
            .await?;
        if q.snapshot_digest.is_some_and(|d| d != r.snapshot_digest) {
            return Err(Error::invalid_params("Stale semantic snapshot"));
        }
        let m = &r.semantics;
        let id = r
            .source_uris
            .iter()
            .position(|uri| uri == &q.uri)
            .ok_or_else(|| Error::invalid_params("Document outside project"))?;
        let contains = |scope: usize, range: Range| {
            m.scopes[scope].source == id && range.start <= q.position && q.position < range.end
        };
        let mut ids: BTreeSet<_> = m
            .symbols
            .iter()
            .filter(|s| contains(s.scope, s.range))
            .map(|s| s.id)
            .collect();
        for reference in m.references.iter().filter(|s| contains(s.scope, s.range)) {
            ids.extend(reference.candidates.iter().copied());
        }
        let definitions: Vec<_> = ids
            .iter()
            .map(|&i| {
                let s = &m.symbols[i];
                json!({"symbol":s,"uri":r.source_uris[m.scopes[s.scope].source]})
            })
            .collect();
        let references: Vec<_> = m
            .references
            .iter()
            .filter(|s| s.state == "resolved" && ids.len() == 1 && ids.contains(&s.candidates[0]))
            .map(|s| Location::new(r.source_uris[m.scopes[s.scope].source].clone(), s.range))
            .collect();
        let state = match ids.len() {
            0 => "unresolved",
            1 => "resolved",
            _ => "ambiguous",
        };
        Ok(
            json!({"snapshotDigest":r.snapshot_digest,"state":state,"definitions":definitions,"references":references}),
        )
    }
}
