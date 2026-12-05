//! The whole suite against live services (`SONDE_IT_TARGETS`), each probe's
//! verdict held to the one `live-verdicts.json` keeps for that store (a store it
//! has none for is printed, not held). A verdict that changed fails the test, so
//! a probe that flips is seen, not passed over. When the change is meant (a
//! probe changed, the store's image moved), write the new ones and commit them:
//!
//!   SONDE_IT_VERDICTS=update scripts/integration.sh ceph rustfs

mod common;

use std::collections::BTreeMap;
use std::path::PathBuf;

use probes::Verdict;
use probes::runner::{self, RunOptions};

/// The verdict of each probe, by store, then by probe id.
type Verdicts = BTreeMap<String, BTreeMap<String, String>>;

fn snapshot_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/live-verdicts.json")
}

fn verdict_name(v: Verdict) -> String {
    serde_json::to_value(v)
        .unwrap()
        .as_str()
        .unwrap()
        .to_string()
}

/// What changed between the verdicts kept for a store and the ones it gave, a line each.
fn changes(
    store: &str,
    kept: &BTreeMap<String, String>,
    got: &BTreeMap<String, String>,
) -> Vec<String> {
    let mut out = vec![];
    for (id, v) in got {
        match kept.get(id) {
            Some(k) if k == v => {}
            Some(k) => out.push(format!("{store}: {id}: {k} -> {v}")),
            None => out.push(format!("{store}: {id}: new, {v}")),
        }
    }
    for (id, k) in kept {
        if !got.contains_key(id) {
            out.push(format!("{store}: {id}: {k}, no longer run"));
        }
    }
    out
}

#[test]
fn changes_are_named() {
    let kept: BTreeMap<String, String> = [("a", "pass"), ("b", "differs"), ("c", "pass")]
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .into();
    let got: BTreeMap<String, String> = [("a", "pass"), ("b", "fail"), ("d", "unsupported")]
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .into();
    assert_eq!(
        changes("s", &kept, &got),
        [
            "s: b: differs -> fail",
            "s: d: new, unsupported",
            "s: c: pass, no longer run"
        ]
    );
    assert_eq!(verdict_name(Verdict::Unsupported), "unsupported");
}

#[test]
fn the_snapshot_reads() {
    let kept: Verdicts =
        serde_json::from_str(&std::fs::read_to_string(snapshot_path()).unwrap()).unwrap();
    for (store, verdicts) in &kept {
        for (id, v) in verdicts {
            let parsed: Result<Verdict, _> =
                serde_json::from_value(serde_json::Value::String(v.clone()));
            assert!(parsed.is_ok(), "{store}: {id}: {v} is no verdict");
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn suite_runs_and_cleans_up() {
    let path = snapshot_path();
    let mut kept: Verdicts =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let update = std::env::var("SONDE_IT_VERDICTS").is_ok_and(|v| v == "update");
    let mut changed = vec![];
    for t in common::targets() {
        let s = &t.sonde;
        let c = s.client(&t.name).unwrap();
        let b = common::bucket_name("probe");
        c.create_bucket(&b, false).await.unwrap();
        let opts = RunOptions {
            bucket: b.clone(),
            allow_temp_buckets: true,
            include_slow: true,
            ..Default::default()
        };
        let id = runner::spawn(s, &t.name, opts);
        let v = s
            .jobs()
            .wait(&id)
            .await
            .unwrap_or_else(|e| panic!("{}: {e}", t.name));
        let run: probes::Run = serde_json::from_value(v).unwrap();
        println!("== {} ==", t.name);
        for r in &run.results {
            println!("{} {:<34} {}", r.verdict.symbol(), r.id, r.summary);
        }
        assert!(run.results.len() >= 40);
        // every probe made requests and kept them
        for r in run.results.iter().filter(|r| r.verdict != Verdict::Skipped) {
            assert!(
                !r.exchanges.is_empty(),
                "{}: {} kept no exchanges",
                t.name,
                r.id
            );
        }
        // nothing left behind
        let left = c
            .list_object_versions(&b, Some("sonde-probe/"), None, None, None)
            .await
            .unwrap();
        assert!(
            left.version.is_empty() && left.delete_marker.is_empty(),
            "{}: leftovers {:?}",
            t.name,
            left.version.iter().map(|v| &v.key).collect::<Vec<_>>()
        );
        let ups = c
            .list_multipart_uploads(&b, None, None, None)
            .await
            .unwrap();
        assert!(ups.upload.is_empty(), "{}: uploads left", t.name);
        let md = probes::report::markdown(std::slice::from_ref(&run));
        assert!(md.contains("| `cond.put-if-none-match` |"));
        let _ = c.delete_bucket(&b).await;
        // each probe's verdict, as kept for this store
        let got: BTreeMap<String, String> = run
            .results
            .iter()
            .map(|r| (r.id.to_string(), verdict_name(r.verdict)))
            .collect();
        if update {
            kept.insert(t.name.clone(), got);
        } else if let Some(k) = kept.get(&t.name) {
            changed.extend(changes(&t.name, k, &got));
        } else {
            println!(
                "{}: no verdicts kept for this store in {}: not held",
                t.name,
                path.display()
            );
        }
    }
    if update {
        std::fs::write(&path, serde_json::to_string_pretty(&kept).unwrap() + "\n").unwrap();
        println!("verdicts written to {}", path.display());
    }
    assert!(
        changed.is_empty(),
        "verdicts that differ from {} (meant? SONDE_IT_VERDICTS=update scripts/integration.sh ceph rustfs, then commit it):\n  {}",
        path.display(),
        changed.join("\n  ")
    );
}
