//! `sonde replay`: a run's requests sent again, to one store or several,
//! and the answers compared with the recording's.

use sonde_analysis::program::ms_text;
use std::io::IsTerminal;
use std::path::PathBuf;
use std::sync::Arc;

use clap::Args;
use reqlog::Record;
use sonde_analysis::profile::{Profile, RequestPrices, profile};
use sonde_analysis::run::RunFile;
use sonde_core::Sonde;

use crate::output::{self, Format};

use super::record::*;

fn bucket_pair(s: &str) -> Result<(String, String), String> {
    s.split_once('=')
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .filter(|(a, b)| !a.is_empty() && !b.is_empty())
        .ok_or_else(|| format!("{s:?}: expected original=target"))
}

/// `sonde replay RUN -e ENDPOINT`: where, and how. It writes under a
/// prefix of its own and removes what it wrote there, always.
#[derive(Args)]
pub struct ReplayArgs {
    /// The run to replay (a file or a name).
    #[arg(value_name = "RUN")]
    file: PathBuf,
    /// The endpoint to replay it on (default: --url, or the only one
    /// configured). Several (`-e a -e b`) replay on each at once, side by
    /// side.
    #[arg(long, short = 'e', value_name = "ENDPOINT")]
    endpoint: Vec<String>,
    /// Use another bucket: original=target (repeatable).
    #[arg(long, value_parser = bucket_pair)]
    bucket: Vec<(String, String)>,
    /// The key prefix the replay writes under (default: replay-<time>/).
    #[arg(long)]
    prefix: Option<String>,
    /// Replay what the dry run says (what it writes, under its prefix, it removes).
    #[arg(long)]
    yes: bool,
    /// The replay's file (default: in the data directory's runs/).
    #[arg(long, short = 'o')]
    out: Option<PathBuf>,
    /// The format written: text or json.
    #[arg(
        long,
        short = 'f',
        value_enum,
        default_value_t,
        hide_possible_values = true
    )]
    format: Format,
}

/// `sonde replay`: the run replayed on its endpoints (one, or several side
/// by side), and the answers compared with the recording's.
pub async fn run(s: &Arc<Sonde>, a: &ReplayArgs) -> anyhow::Result<i32> {
    use sonde_analysis::replay::{self as rp, ReplayOptions};
    if a.endpoint.len() > 1 {
        return replay_many(s, a).await;
    }
    let (asked, original) = super::runs::open(s, &a.file)?;
    // with none configured, the AWS default chain, as `run` records through
    let ep = super::endpoint_to_record(s, a.endpoint.first().map(String::as_str)).await?;
    let base = s.client(&ep)?;
    let prefix = match &a.prefix {
        Some(p) => rp::normalize_prefix(p).map_err(super::usage)?,
        None => rp::default_prefix(),
    };
    let opts = ReplayOptions {
        prefix: prefix.clone(),
        buckets: a.bucket.clone(),
    };
    let plan = rp::plan(&original.records, &opts);
    let relies = probes::relies::relied_on(&original.records);
    let mut buckets: Vec<String> = original
        .records
        .iter()
        .filter_map(|r| r.bucket.as_deref().map(|b| opts_bucket(&opts, b)))
        .collect();
    buckets.sort();
    buckets.dedup();
    let color = std::io::stderr().is_terminal();
    eprintln!(
        "Replay {} from {} on {ep} ({}), under {prefix} in {}.",
        output::count(plan.requests, "request"),
        asked.display(),
        base.config().endpoint,
        buckets.join(", ")
    );
    eprintln!(
        "  {} and {}, all under that prefix: nothing outside it is touched.",
        output::count(plan.writes, "write"),
        output::count(plan.deletes, "delete"),
    );
    for line in before_lines(&plan, &relies, buckets.first()) {
        eprintln!("  {line}");
    }
    for (why, n) in &plan.skipped {
        eprintln!("  {n} left out: {why}");
    }
    eprintln!("  Afterwards, everything under {prefix} is deleted.");
    if !a.yes {
        return Ok(dry_run(a, &plan, &prefix, std::slice::from_ref(&ep)));
    }
    let path = match &a.out {
        Some(p) => p.clone(),
        None => {
            let dir = s.paths().runs();
            std::fs::create_dir_all(&dir)?;
            sonde_analysis::run::fresh_path(
                &dir,
                &format!("{}-replay", chrono::Local::now().format("%Y%m%d-%H%M%S")),
            )
        }
    };
    let show = color;
    let run = rp::replay_to_file(&base, &original, &opts, &path, |i, n| {
        if show {
            eprint!("{}{i}/{n}", sonde_fmt::erase_line());
        }
    })
    .await
    .map_err(|e| anyhow::anyhow!(e))?;
    let _ = sonde_analysis::run::compress(&path);
    if show {
        eprint!("{}", sonde_fmt::erase_line());
    }
    eprintln!(
        "Removed {}{} under {prefix}.",
        output::count(run.removed, "object"),
        match run.removed_versions {
            0 => String::new(),
            n => format!(
                " and the {} a versioned bucket keeps",
                output::count(n, "version or delete marker")
                    .replace("version or delete markers", "versions and delete markers")
            ),
        }
    );
    if run.remaining > 0 {
        // each thing once, by what it is
        let kinds: Vec<String> = [
            (run.remaining_objects, "object"),
            (run.remaining_versions, "older version"),
            (run.remaining_markers, "delete marker"),
        ]
        .iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, what)| output::count(*n, what))
        .collect();
        eprintln!(
            "sonde: {} still under {prefix}: the store would not delete {}. `sonde bucket size -b BUCKET -p {prefix}` shows what is there.",
            kinds.join(", "),
            if run.remaining == 1 { "it" } else { "them" }
        );
    }
    if run.unaborted_uploads > 0 {
        eprintln!(
            "sonde: {} under {prefix} would not abort: {} parts stay billed. `sonde bucket uploads` lists what is unfinished.",
            output::count(run.unaborted_uploads, "multipart upload"),
            if run.unaborted_uploads == 1 {
                "its"
            } else {
                "their"
            }
        );
    }
    let left_behind = run.remaining > 0 || run.unaborted_uploads > 0;
    let c = run.comparison;
    // what it relies on, asked of the store it was replayed on
    let relied = answer_relies(s, &ep, buckets.first(), &relies, &path).await;
    let replayed = RunFile::open(&path).ok();
    let costs = vec![
        store_cost(s, &original.header.endpoint, &original.records),
        store_cost(s, &ep, replayed.as_ref().map_or(&[][..], |r| &r.records)),
    ];
    match a.format {
        Format::Json => {
            let doc = serde_json::json!({
                "plan": plan,
                "run": path,
                "comparison": c,
                "tried": run.tried,
                "relies": relied,
                "fit": probes::relies::fit(&relied, &ep, asked_of(&c)),
                "cost": costs,
                "removed": run.removed,
                "removedVersions": run.removed_versions,
                "remaining": run.remaining,
                "remainingObjects": run.remaining_objects,
                "remainingVersions": run.remaining_versions,
                "remainingMarkers": run.remaining_markers,
                "unabortedUploads": run.unaborted_uploads,
            });
            output::print_json(&doc)
        }
        _ => {
            let out = std::io::stdout().is_terminal();
            print_comparison(&c, out);
            if let Some(replayed) = &replayed {
                print_latency(
                    &original.records,
                    &replayed.records,
                    (&original.header.endpoint, &replayed.header.endpoint),
                    &request_prices_for(s, &original.header.endpoint),
                );
            }
            println!("\ncost  {}", cost_line(&costs));
            let program = program_of(&original.header);
            for line in relies_lines(&program, &ep, &relied, Some((&c, &run.tried)), out) {
                println!("{line}");
            }
            eprintln!("{}", paint(&format!("run: {}", path.display()), "2", color));
        }
    }
    // what it wrote and could not remove is a failure, whatever the answers
    Ok(if left_behind {
        70
    } else {
        replay_exit(0, c.differ(), usize::from(breaks(&relied, &ep, &c)))
    })
}

/// Whether the program will not run on `store` as it is (its fit).
fn breaks(
    relied: &[probes::relies::Relied],
    store: &str,
    c: &sonde_analysis::replay::Comparison,
) -> bool {
    probes::relies::fit(relied, store, asked_of(c)).fit == probes::relies::Fits::Breaks
}

/// What the replay compared as `c` asked of its store.
pub(super) fn asked_of(c: &sonde_analysis::replay::Comparison) -> probes::relies::Asked {
    probes::relies::Asked {
        requests: c.compared + c.unmatched.values().sum::<usize>(),
        compared: c.compared,
        differ: c.differ(),
    }
}

/// One run replayed on several stores at once: each answers under its
/// own prefix (cleaned up after), and the stores are compared side by side:
/// how many answers differ from the recording, and each kind's p95.
async fn replay_many(s: &Arc<Sonde>, a: &ReplayArgs) -> anyhow::Result<i32> {
    use sonde_analysis::replay::{self as rp, ReplayOptions};
    let (asked, original) = super::runs::open(s, &a.file)?;
    let prefix = match &a.prefix {
        Some(p) => rp::normalize_prefix(p).map_err(super::usage)?,
        None => rp::default_prefix(),
    };
    let opts = ReplayOptions {
        prefix: prefix.clone(),
        buckets: a.bucket.clone(),
    };
    let plan = rp::plan(&original.records, &opts);
    let relies = probes::relies::relied_on(&original.records);
    let first_bucket = rp::buckets_of(&original.records, &opts).into_iter().next();
    let mut targets = Vec::new();
    for e in &a.endpoint {
        let id = super::endpoint(s, Some(e))?;
        targets.push((id.clone(), s.client(&id)?));
    }
    eprintln!(
        "Replay {} from {} on {} at once, under {prefix} on each ({}, {}; deleted afterwards).",
        output::count(plan.requests, "request"),
        asked.display(),
        a.endpoint.join(", "),
        output::count(plan.writes, "write"),
        output::count(plan.deletes, "delete")
    );
    for line in before_lines(&plan, &relies, first_bucket.as_ref()) {
        eprintln!("  {line}");
    }
    if !a.yes {
        let ids: Vec<String> = targets.iter().map(|(id, _)| id.clone()).collect();
        return Ok(dry_run(a, &plan, &prefix, &ids));
    }
    let dir = s.paths().runs();
    std::fs::create_dir_all(&dir)?;
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let runs = futures::future::join_all(targets.iter().map(|(id, client)| {
        let path = sonde_analysis::run::fresh_path(&dir, &format!("{stamp}-replay-{id}"));
        let (original, opts) = (&original, &opts);
        async move {
            let run = rp::replay_to_file(client, original, opts, &path, |_, _| {}).await;
            let _ = sonde_analysis::run::compress(&path);
            (id.clone(), path, run)
        }
    }))
    .await;
    let prices = request_prices_for(s, &original.header.endpoint);
    let before = profile(&original.records, &prices);
    let mut columns = vec![original.header.endpoint.clone()];
    let mut stores = Vec::new();
    let mut differ_total = 0;
    let mut failed = 0;
    // each store that failed, with why: said in JSON beside the others (41.0:
    // left out, and the answer read as the others' alone)
    let mut errors: std::collections::BTreeMap<String, String> = Default::default();
    let mut costs = vec![store_cost(s, &original.header.endpoint, &original.records)];
    for (id, path, run) in runs {
        let run = match run {
            Ok(r) => r,
            Err(e) => {
                eprintln!("sonde: {id}: {e}");
                errors.insert(id.clone(), e.to_string());
                failed += 1;
                continue;
            }
        };
        differ_total += run.comparison.differ();
        if run.remaining > 0 || run.unaborted_uploads > 0 {
            let why = format!(
                "{} and {} still under {prefix}: the store would not remove what the replay wrote",
                output::count(run.remaining, "object or version")
                    .replace("object or versions", "objects or versions"),
                output::count(run.unaborted_uploads, "unfinished upload"),
            );
            eprintln!("sonde: {id}: {why}");
            errors.insert(id.clone(), why);
            failed += 1;
        }
        let replayed = RunFile::open(&path).map_err(|e| anyhow::anyhow!(e))?;
        let relied = answer_relies(s, &id, first_bucket.as_ref(), &relies, &path).await;
        columns.push(id.clone());
        costs.push(store_cost(s, &id, &replayed.records));
        stores.push((
            id,
            path,
            run.comparison,
            profile(&replayed.records, &prices),
            relied,
            run.tried,
        ));
    }
    let kinds: Vec<(String, bool)> = before
        .groups
        .iter()
        .map(|g| (g.kind.clone(), g.missed))
        .collect();
    let p95 = |p: &Profile, op: &str, missed: bool| {
        p.groups
            .iter()
            .find(|g| g.kind == op && g.missed == missed)
            .map(|g| g.p95_ms)
    };
    if matches!(a.format, Format::Json) {
        // each store in the order asked: its answers, or why it has none
        let entries = targets.iter().map(|(id, _)| {
            let mut store = match stores.iter().find(|(sid, ..)| sid == id) {
                Some((id, path, c, p, relied, tried)) => serde_json::json!({
                    "endpoint": id,
                    "run": path,
                    "comparison": c,
                    "latency": sonde_analysis::profile::latency_changes(&before, p),
                    "tried": tried,
                    "relies": relied,
                    "fit": probes::relies::fit(relied, id, asked_of(c)),
                }),
                None => serde_json::json!({ "endpoint": id }),
            };
            if let Some(why) = errors.get(id) {
                store["error"] =
                    super::Coded::new("failed", super::said(why), None).json()["error"].take();
            }
            store
        });
        let doc = serde_json::json!({
            "plan": plan,
            "cost": costs,
            "stores": entries.collect::<Vec<_>>(),
        });
        output::print_json(&doc);
    } else {
        let mut rows: Vec<Vec<String>> = vec![{
            let mut r = vec!["answers that differ".to_string(), "—".to_string()];
            r.extend(
                stores
                    .iter()
                    .map(|(_, _, c, _, _, _)| format!("{} of {}", c.differ(), c.compared)),
            );
            r
        }];
        // each store's request cost at its own vendor's prices
        rows.push(
            costs
                .iter()
                .fold(vec!["request cost".to_string()], |mut r, c| {
                    r.push(money(c));
                    r
                }),
        );
        for (op, missed) in &kinds {
            let name = if *missed {
                format!("{op} (not found)")
            } else {
                op.clone()
            };
            let mut r = vec![
                format!("{name} p95"),
                p95(&before, op, *missed).map(ms_text).unwrap_or_default(),
            ];
            r.extend(
                stores
                    .iter()
                    .map(|(_, _, _, p, _, _)| p95(p, op, *missed).map(ms_text).unwrap_or_default()),
            );
            rows.push(r);
        }
        let mut headers = vec![""];
        headers.extend(columns.iter().map(String::as_str));
        output::print(&headers, &rows);
        let color = std::io::stdout().is_terminal();
        let program = program_of(&original.header);
        for (id, _, c, _, relied, tried) in &stores {
            for line in relies_lines(&program, id, relied, Some((c, tried)), color) {
                println!("{line}");
            }
        }
        for (id, path, ..) in &stores {
            eprintln!("{id}: {}", path.display());
        }
    }
    let broke = stores
        .iter()
        .filter(|(id, _, c, _, relied, _)| breaks(relied, id, c))
        .count();
    Ok(replay_exit(failed, differ_total, broke))
}

/// A dry run's end (exit 4): what `--yes` does; with `-f json`, the plan
/// on stdout (`replay-plan.schema.json`), as every `-f json` answer is JSON
/// (41.0: none).
fn dry_run(
    a: &ReplayArgs,
    plan: &sonde_analysis::replay::Plan,
    prefix: &str,
    endpoints: &[String],
) -> i32 {
    eprintln!("\ndry run: to replay, run again with --yes");
    if matches!(a.format, Format::Json) {
        output::print_json(&serde_json::json!({
            "plan": plan,
            "prefix": prefix,
            "endpoints": endpoints,
        }));
    }
    4
}

/// What a dry run adds to the plan: the stand-ins written first, and the
/// probes of what the program relies on.
fn before_lines(
    plan: &sonde_analysis::replay::Plan,
    relies: &[probes::relies::Reliance],
    bucket: Option<&String>,
) -> Vec<String> {
    let mut out = Vec::new();
    if plan.seeds > 0 {
        out.push(format!(
            "First, {} ({}) for what the run read and had not written.",
            output::count(plan.seeds, "stand-in"),
            output::bytes(plan.seed_bytes)
        ));
    }
    if let (false, Some(b)) = (relies.is_empty(), bucket) {
        out.push(format!(
            "Then {} of what it relies on, under {b}/sonde-probe/ (removed after).",
            output::count(relies.len(), "probe")
        ));
    }
    out
}

/// The probes of what the program relies on, run on `endpoint` in
/// `bucket`; kept with the replay's run for the app. A failure to run them
/// is said, and leaves the list empty.
async fn answer_relies(
    s: &Arc<Sonde>,
    endpoint: &str,
    bucket: Option<&String>,
    relies: &[probes::relies::Reliance],
    run: &std::path::Path,
) -> Vec<probes::relies::Relied> {
    let Some(bucket) = bucket else {
        return Vec::new();
    };
    match probes::relies::answer(s, endpoint, bucket, relies).await {
        Ok(r) => {
            if !r.is_empty() {
                sonde_analysis::index::set(
                    run,
                    sonde_analysis::index::Change::Relies(
                        serde_json::to_value(&r).unwrap_or_default(),
                    ),
                );
            }
            r
        }
        Err(e) => {
            eprintln!(
                "sonde: {endpoint}: the probes of what the program relies on did not run: {e}"
            );
            probes::relies::unasked(relies)
        }
    }
}

/// The name a program goes by in "what it relies on".
pub(super) fn program_of(h: &sonde_analysis::run::RunHeader) -> String {
    sonde_analysis::program::key_of(h).unwrap_or_else(|| "the program".into())
}

/// "What etl relies on, and how rfs answers": a line a probe.
pub(super) fn relies_lines(
    program: &str,
    endpoint: &str,
    relied: &[probes::relies::Relied],
    tried: Option<(
        &sonde_analysis::replay::Comparison,
        &sonde_analysis::tried::Tried,
    )>,
    color: bool,
) -> Vec<String> {
    use probes::Verdict;
    let mut out = vec![String::new()];
    if !relied.is_empty() {
        out.push(paint(
            &format!("What {program} relies on, and how {endpoint} answers"),
            "1",
            color,
        ));
    }
    let wide = relied.iter().map(|r| r.on.probe.len()).max().unwrap_or(0);
    let label = relied
        .iter()
        .map(|r| r.verdict.label().len())
        .max()
        .unwrap_or(0);
    for r in relied {
        let tone = match r.verdict {
            Verdict::Pass => "32",
            Verdict::Fail => "31",
            _ => "33",
        };
        let mut line = format!(
            "  {} {:<label$}  {:<wide$}  {} ×{}",
            paint(r.verdict.symbol(), tone, color),
            r.verdict.label(),
            r.on.probe,
            r.on.kind,
            r.on.requests,
        );
        if r.verdict != Verdict::Pass && !r.summary.is_empty() {
            line.push_str(&paint(&format!("  {}", r.summary), "2", color));
        }
        out.push(line);
    }
    // the verdict in a line, by what was tried there, why not, and what was
    // not tried
    if let Some((c, tried)) = tried {
        let fit = probes::relies::fit(relied, endpoint, asked_of(c));
        let tone = match fit.fit {
            probes::relies::Fits::Fits => "32",
            probes::relies::Fits::Caveats | probes::relies::Fits::Untried => "33",
            probes::relies::Fits::Breaks => "31",
        };
        out.push(paint(&fit.says, tone, color));
        out.extend(fit.reasons.iter().map(|r| format!("  - {}", r.says)));
        // (a body sent whole and signed is every client's: not worth a line)
        let framed =
            |f: &&sonde_analysis::tried::Framed| f.recorded != f.program || f.chunk_bytes.is_some();
        for f in tried.framing.iter().filter(framed) {
            out.push(paint(&format!("  {}", f.says), "2", color));
        }
        if !tried.untried.is_empty() {
            out.push(paint("Not tried there:", "2", color));
            let said = tried.untried.iter().map(|u| format!("  - {}", u.says));
            out.extend(said.map(|l| paint(&l, "2", color)));
        }
    }
    out
}

/// A store's request cost for `records`, at its vendor's prices.
fn store_cost(s: &Sonde, endpoint: &str, records: &[reqlog::Record]) -> serde_json::Value {
    let prices = request_prices_for(s, endpoint);
    let c = profile(records, &prices).cost;
    serde_json::json!({ "endpoint": endpoint, "amount": c.amount, "currency": c.currency })
}

fn money(c: &serde_json::Value) -> String {
    sonde_analysis::program::money_text(
        c["amount"].as_f64().unwrap_or(0.0),
        c["currency"].as_str().unwrap_or(""),
    )
}

/// Each store's request cost, the recording's first.
fn cost_line(costs: &[serde_json::Value]) -> String {
    costs
        .iter()
        .map(|c| format!("{} on {}", money(c), c["endpoint"].as_str().unwrap_or("")))
        .collect::<Vec<_>>()
        .join(" → ")
        + " (requests, at each store's prices)"
}

/// What a replay exits with: a store it could not be replayed on is a
/// failure (70), whatever the others answered; a store the program will not
/// run on as it is, 1 (as a probe that failed); answers that differ, 2.
fn replay_exit(failed: usize, differ: usize, broke: usize) -> i32 {
    if failed > 0 {
        70
    } else if broke > 0 {
        1
    } else if differ > 0 {
        2
    } else {
        0
    }
}

fn opts_bucket(o: &sonde_analysis::replay::ReplayOptions, b: &str) -> String {
    o.buckets
        .iter()
        .find(|(from, _)| from == b)
        .map(|(_, to)| to.clone())
        .unwrap_or_else(|| b.to_string())
}

fn print_comparison(c: &sonde_analysis::replay::Comparison, color: bool) {
    let mut head = format!(
        "{} compared: {} the same",
        output::grouped(c.compared as u64),
        output::grouped(c.same as u64)
    );
    if c.differ() > 0 {
        head.push_str(&format!(
            " · {}",
            paint(
                &format!("{} differ", output::grouped(c.differ() as u64)),
                "33",
                color
            )
        ));
    }
    if c.environment > 0 {
        head.push_str(&format!(
            " · {} because the target already held it",
            c.environment
        ));
    }
    println!("{}", paint(&head, "1", color));
    for d in &c.differences {
        let mut line = format!(
            "{} {:<24} recorded {} → replay {}   ×{}   e.g. {}",
            paint("✗", "33", color),
            d.kind,
            d.original,
            d.replay,
            d.count,
            d.example
        );
        if !d.conditions.is_empty() {
            line.push_str(&paint(
                &format!("  ({})", d.conditions.join(", ")),
                "2",
                color,
            ));
        }
        println!("{line}");
    }
    if c.differ() > 0 {
        println!(
            "{}",
            paint(
                "  each is this store's answer to a request the program sent, where the recording got another: what a program here would get instead",
                "2",
                color
            )
        );
    }
    for (why, n) in &c.unmatched {
        let line = if why == "not replayed" {
            format!("  {n} not replayed")
        } else {
            format!("  {n} not replayed: {why}")
        };
        println!("{}", paint(&line, "2", color));
    }
}

/// The same workload on two stores: each kind's p50 and p95 on each, slowest change first.
fn print_latency(a: &[Record], b: &[Record], names: (&str, &str), prices: &RequestPrices) {
    let changes =
        sonde_analysis::profile::latency_changes(&profile(a, prices), &profile(b, prices));
    if changes.is_empty() {
        return;
    }
    let rows: Vec<Vec<String>> = changes
        .iter()
        .take(10)
        .map(|c| {
            let ratio = c.p95_ms.1.max(0.01) / c.p95_ms.0.max(0.01);
            vec![
                if c.missed {
                    format!("{} (not found)", c.kind)
                } else {
                    c.kind.clone()
                },
                format!("{} → {}", ms_text(c.p50_ms.0), ms_text(c.p50_ms.1)),
                format!("{} → {}", ms_text(c.p95_ms.0), ms_text(c.p95_ms.1)),
                format!("{ratio:.1}×"),
            ]
        })
        .collect();
    println!(
        "\nlatency, {} → {}\n{}",
        names.0,
        names.1,
        output::table(&["kind", "p50", "p95", "p95 ×"], &rows)
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_replay_that_failed_on_a_store_does_not_exit_as_if_all_agreed() {
        assert_eq!(replay_exit(0, 0, 0), 0);
        assert_eq!(replay_exit(0, 3, 0), 2);
        assert_eq!(replay_exit(0, 3, 1), 1);
        assert_eq!(replay_exit(1, 0, 0), 70);
        assert_eq!(replay_exit(2, 3, 1), 70);
    }
}
