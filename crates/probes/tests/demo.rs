//! The probe suite against sonde's own demo store, its verdicts held to
//! `demo-verdicts.txt`: the demo store is the offline twin of S3 that fixes
//! and trials are checked on, so a verdict that moves is a change to say
//! (and, where it is a deliberate difference, to list in docs/probes.md).
//! `SONDE_BLESS=1` rewrites the file.

use std::fmt::Write as _;
use std::path::Path;

use probes::runner::{self, RunOptions};

#[tokio::test(flavor = "multi_thread")]
async fn the_demo_store_answers_the_probes_as_s3_does() {
    let dir = tempfile::tempdir().unwrap();
    let s = sonde_core::Sonde::open(sonde_core::Paths::rooted(dir.path())).unwrap();
    sonde_core::demo::install(&s).await.unwrap();
    let opts = RunOptions {
        bucket: "demo".into(),
        allow_temp_buckets: true,
        include_slow: true,
        ..Default::default()
    };
    let id = runner::spawn(&s, "demo", opts);
    let v = s.jobs().wait(&id).await.unwrap();
    let run: probes::Run = serde_json::from_value(v).unwrap();
    let mut got = String::new();
    for r in &run.results {
        writeln!(got, "{:<34} {}", r.id, r.verdict.label()).unwrap();
    }
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/demo-verdicts.txt");
    if std::env::var_os("SONDE_BLESS").is_some() {
        std::fs::write(&path, &got).unwrap();
    }
    let want = std::fs::read_to_string(&path).unwrap_or_default();
    let why: String = run
        .results
        .iter()
        .filter(|r| r.verdict != probes::Verdict::Pass)
        .map(|r| format!("{}: {}\n", r.id, r.summary))
        .collect();
    assert_eq!(got, want, "the demo store's verdicts moved:\n{why}");
}
