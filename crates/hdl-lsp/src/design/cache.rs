//! One immutable snapshot per server. No files, compiler output, or tool
//! permissions are looked up through this cache. Concurrent misses may rebuild.
use super::*;
use std::sync::Mutex;

type Key = [u8; 32];
#[derive(Default)]
pub(crate) struct Cache(Mutex<Option<(Key, Arc<Report>)>>);
impl Cache {
    pub(super) fn get(&self, key: Key) -> Option<Arc<Report>> {
        let state = self.0.lock().ok()?;
        let (stored, report) = state.as_ref()?;
        (*stored == key).then(|| report.clone())
    }
    pub(super) fn put(&self, key: Key, report: Arc<Report>) {
        if let Ok(mut state) = self.0.lock() {
            let old = state.replace((key, report));
            drop(state);
            drop(old);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, time::Instant};
    const TEXT: &str = "module top; localparam N=3; endmodule\n";

    #[test]
    fn reuse_requires_same_root_files_configuration_and_editor_versions() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let path = root.join("top.sv");
        fs::write(&path, TEXT).unwrap();
        let cache = Arc::<Cache>::default();
        let run = |version: Option<i32>, single_unit: bool| {
            let mut ctx = Context {
                cache: Some(cache.clone()),
                single_unit,
                ..Default::default()
            };
            if let Some(v) = version {
                let doc = Document::parse(TEXT.into(), v).unwrap().0;
                ctx.buffers
                    .insert(uri(&path).unwrap(), Buffer::Sv(Arc::new(doc)));
            }
            build(&root, &root, None, "design", ctx).unwrap()
        };
        let first = run(None, false);
        assert!(Arc::ptr_eq(&first, &run(None, false)));
        let open = run(Some(1), false);
        assert!(!Arc::ptr_eq(&first, &open));
        let newer = run(Some(2), false);
        assert!(!Arc::ptr_eq(&open, &newer));
        assert!(Arc::ptr_eq(&newer, &run(Some(2), false)));
        fs::write(&path, TEXT.replace("N=3", "N=4")).unwrap();
        let changed = run(Some(2), false);
        assert_ne!(newer.input_digest, changed.input_digest);
        assert_eq!(newer.snapshot_digest, changed.snapshot_digest);
        let other = run(Some(2), true);
        assert_ne!(changed.snapshot_digest, other.snapshot_digest);
        let closed = run(None, true);
        assert_ne!(other.snapshot_digest, closed.snapshot_digest);
        fs::write(root.join("bsv-rtl.lock.json"), "{}").unwrap();
        assert_ne!(closed.snapshot_digest, run(None, true).snapshot_digest);
        let second = tempfile::tempdir().unwrap();
        let root2 = second.path().canonicalize().unwrap();
        fs::write(root2.join("top.sv"), TEXT).unwrap();
        fs::remove_file(root.join("bsv-rtl.lock.json")).unwrap();
        fs::write(&path, TEXT).unwrap();
        let same = run(None, false);
        let another = build(
            &root2,
            &root2,
            None,
            "design",
            Context {
                cache: Some(cache),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(same.snapshot_digest, another.snapshot_digest);
        assert_ne!(same.root_uri, another.root_uri);
    }

    #[test]
    #[ignore = "run in release mode for local performance measurements"]
    fn semantic_cache_benchmark() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        fs::write(
            root.join("top.sv"),
            "module leaf #(parameter W=1); logic [W-1:0] x; endmodule
            module top; for(genvar i=0;i<128;i++) begin: g leaf #(.W(i+1)) u(); end endmodule",
        )
        .unwrap();
        let cache = Arc::<Cache>::default();
        let run = |cached: bool| {
            build(
                &root,
                &root,
                None,
                "design",
                Context {
                    cache: cached.then(|| cache.clone()),
                    ..Default::default()
                },
            )
            .unwrap()
        };
        let warm = run(true);
        assert_eq!(warm.interfaces.elaboration.instances.len(), 129);
        assert!(warm.interfaces.elaboration.issues.is_empty());
        assert_eq!(
            serde_json::to_value(&warm).unwrap(),
            serde_json::to_value(run(false)).unwrap()
        );
        for cached in [false, true] {
            let mut times = Vec::new();
            for _ in 0..51 {
                let start = Instant::now();
                let report = run(cached);
                times.push(start.elapsed());
                assert_eq!(Arc::ptr_eq(&report, &warm), cached);
            }
            times.sort();
            println!(
                "cached={cached} 129 instances, 51 samples, median {:?}, p95 {:?}",
                times[25], times[48]
            );
        }
    }
}
