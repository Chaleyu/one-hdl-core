//! On-demand queries over the same immutable design snapshot as M22.
use super::*;
use crate::tools;
use hdl_trace::{Direction, Limits, Trace};
use std::collections::BTreeSet;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Request {
    root_uri: Url,
    target: Option<String>,
    xpr: Option<PathBuf>,
    #[serde(default)]
    single_unit: bool,
    #[serde(default)]
    defines: Vec<String>,
    snapshot_digest: String,
    input_digest: Option<String>,
    signal: String,
    max_depth: Option<usize>,
    max_links: Option<usize>,
    #[serde(default)]
    verify_slang: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResultSet {
    schema: u32,
    pub status: &'static str,
    root_uri: Url,
    source_uris: Vec<Url>,
    input_digest: String,
    snapshot_digest: String,
    open_versions: BTreeMap<Url, i32>,
    issues: Vec<String>,
    #[serde(flatten)]
    trace: Trace,
    verification: Option<Verification>,
}

type Connection = (String, String, &'static str);

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Verification {
    status: &'static str,
    version: Option<String>,
    compiler: hdl_tools::Report,
    dependencies: BTreeSet<String>,
    import_error: Option<String>,
    matched: usize,
    unknown: usize,
    core_only: Vec<Connection>,
    slang_only: Vec<Connection>,
    different_definitions: Vec<String>,
    opaque_links: usize,
}

impl Report {
    async fn verify_trace(&self, trace: &Trace) -> io::Result<Verification> {
        let collection = self.collect_compiler(Tool::Slang).await?;
        let c = collection.capture;
        let mut check = Verification {
            status: "blocked",
            version: c.version,
            compiler: collection.compiler,
            dependencies: c.dependencies,
            import_error: c.error,
            matched: 0,
            unknown: 0,
            core_only: vec![],
            slang_only: vec![],
            different_definitions: vec![],
            opaque_links: 0,
        };
        let Some(facts) = c.slang else {
            return Ok(check);
        };
        let mut valid = BTreeSet::new();
        let mut seen = BTreeSet::new();
        for signal in &trace.nodes {
            let inst = &self.interfaces.elaboration.instances[signal.instance];
            if !seen.insert(signal.instance) {
                continue;
            }
            let node = &self.hierarchy.nodes[inst.node];
            let Some(external) = facts.instances.get(&inst.path) else {
                check.unknown += 1;
                continue;
            };
            let Some(site) = external
                .definition
                .as_ref()
                .and_then(|s| collection.positions.get(s))
            else {
                check.unknown += 1;
                continue;
            };
            if external.module == node.name && site == (node.source, node.selection.start) {
                valid.insert(inst.path.as_str());
            } else {
                check.different_definitions.push(inst.path.clone());
            }
        }
        let supported = |s: &str| {
            s.rsplit_once('.')
                .is_some_and(|(path, _)| valid.contains(path))
        };
        let local: BTreeSet<_> = trace
            .links
            .iter()
            .map(|e| (e.from.clone(), e.to.clone(), e.kind))
            .collect();
        check.opaque_links = facts.opaque_links;
        let incomplete =
            facts.skipped > 0 || facts.opaque_links > 0 || !collection.analysis_issues.is_empty();
        for edge in &local {
            if !supported(&edge.0) || !supported(&edge.1) {
                check.unknown += 1;
            } else if facts.links.contains(edge) {
                check.matched += 1;
            } else if incomplete {
                check.unknown += 1;
            } else {
                check.core_only.push(edge.clone());
            }
        }
        // Do not compare the opposite direction, a depth frontier, or any
        // adjacency list cut short by the link budget.
        for edge in facts.links.difference(&local) {
            if (trace.expanded_outputs.contains(&edge.0) || trace.expanded_inputs.contains(&edge.1))
                && (supported(&edge.0) || supported(&edge.1))
            {
                if trace
                    .stops
                    .iter()
                    .any(|s| s.path == edge.0 || s.path == edge.1)
                    || !collection.analysis_issues.is_empty()
                {
                    check.unknown += 1;
                } else if check.slang_only.len() < 4096 {
                    check.slang_only.push(edge.clone());
                } else {
                    check.unknown += 1;
                }
            }
        }
        check.status = if !check.core_only.is_empty()
            || !check.slang_only.is_empty()
            || !check.different_definitions.is_empty()
        {
            "mismatch"
        } else if check.unknown > 0
            || check.matched == 0
            || check.version.is_none()
            || trace.truncated
            || incomplete
        {
            "partial"
        } else {
            "matched"
        };
        Ok(check)
    }

    pub async fn signal_trace(
        &self,
        signal: &str,
        direction: Direction,
        limits: Limits,
        verify_slang: bool,
    ) -> io::Result<ResultSet> {
        limits.validate().map_err(invalid)?;
        let elab = &self.interfaces.elaboration;
        let trace = self
            .interfaces
            .trace
            .graph(&self.hierarchy, &elab.instances, &self.semantics)
            .map_err(invalid)?
            .trace(signal, direction, limits)
            .map_err(invalid)?;
        let verification = if verify_slang {
            Some(self.verify_trace(&trace).await?)
        } else {
            None
        };
        let mut issues = self.input.issues.clone();
        issues.extend(elab.issues.iter().cloned());
        let status = match verification.as_ref().map(|v| v.status) {
            Some(status @ ("blocked" | "mismatch" | "partial")) => status,
            _ if trace.truncated
                || trace.stops.iter().any(|s| s.reason != "open-port")
                || !issues.is_empty() =>
            {
                "partial"
            }
            _ => "complete",
        };
        Ok(ResultSet {
            schema: 1,
            status,
            root_uri: self.root_uri.clone(),
            source_uris: self.source_uris.clone(),
            input_digest: self.input_digest.clone(),
            snapshot_digest: self.snapshot_digest.clone(),
            open_versions: self.open_versions.clone(),
            issues,
            trace,
            verification,
        })
    }
}

impl Backend {
    async fn trace_direction(&self, q: Request, direction: Direction) -> Result<ResultSet> {
        if q.verify_slang && !tools::enabled(Tool::Slang) {
            return Err(Error::invalid_params("Slang verification is disabled"));
        }
        let query = Query {
            root_uri: q.root_uri,
            xpr: q.xpr,
            target: q.target,
            defines: q.defines,
            single_unit: q.single_unit,
        };
        let before = self.design(query.clone()).await?;
        if before.snapshot_digest != q.snapshot_digest
            || q.input_digest.is_some_and(|d| before.input_digest != d)
        {
            return Err(Error::invalid_params("Stale design snapshot"));
        }
        let default = Limits::default();
        let limits = Limits {
            max_depth: q.max_depth.unwrap_or(default.max_depth),
            max_links: q.max_links.unwrap_or(default.max_links),
        };
        let result = {
            let _permit = tools::SLOTS
                .acquire()
                .await
                .map_err(|_| Error::internal_error())?;
            before
                .signal_trace(&q.signal, direction, limits, q.verify_slang)
                .await
                .map_err(|e| Error::invalid_params(e.to_string()))?
        };
        before
            .check_snapshot(self.design(query).await?.as_ref())
            .map_err(|e| Error::invalid_params(e.to_string()))?;
        Ok(result)
    }
    pub(crate) async fn signal_trace(&self, q: Request) -> Result<ResultSet> {
        self.trace_direction(q, Direction::Both).await
    }
    pub(crate) async fn signal_drivers(&self, q: Request) -> Result<ResultSet> {
        self.trace_direction(q, Direction::Drivers).await
    }
    pub(crate) async fn signal_loads(&self, q: Request) -> Result<ResultSet> {
        self.trace_direction(q, Direction::Loads).await
    }
}
