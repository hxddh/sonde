//! A run limited by its client's concurrency ([`crate::depth::Limit`]'s
//! `concurrency`): whether more at once bought more ([`at_once`], the
//! app's "More at once, more done?" chart, read the same way), and, unless
//! it did not, the client's settings that let it keep more at once
//! ([`fixes`]): an SDK's pool, or an engine's (DuckDB 2.0's async I/O).

use std::borrow::Cow;

use reqlog::Record;
use serde::Serialize;

use crate::engines::{Setting, Tool};
use crate::fixes::Fix;
use crate::profile::Profile;

/// Whether more requests at once got more done, over the run's slices:
/// each slice's mean in flight against its requests a second.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AtOnce {
    /// `rises` (what got done grew with what was in flight: a larger pool
    /// should finish sooner), `flat` (from `from` at once it held near
    /// `rate`: past the client, the store or the network is the limit),
    /// `narrow` (about as many at once throughout, `from`: too little
    /// change to tell).
    pub reading: &'static str,
    /// `flat`: from about how many at once it held; `narrow`: how many at
    /// once, the slices' median.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<f64>,
    /// `flat`: the requests a second it held near. (Not `level`, which
    /// `show -f json` leaves out at any depth.)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rate: Option<f64>,
    /// The slices it is read of.
    pub slices: usize,
}

/// The fewest slices a reading is made of (the app's `SAT_LEAST`).
const LEAST: usize = 6;

/// The lower median (the app's): the middle one, or the lower of two.
fn median(mut v: Vec<f64>) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(f64::total_cmp);
    v[(v.len() - 1) / 2]
}

/// Whether more at once bought more, as the app's chart reads it
/// (`saturationOf`, by requests): the slices by how many were in flight,
/// the most third against the fewest. None under [`LEAST`] slices, or of a
/// run written before 37.0 (no mean in flight a slice).
pub fn at_once(p: &Profile) -> Option<AtOnce> {
    let end = p.start_ms + p.wall_ms;
    let points: Vec<(f64, f64)> = p
        .rate
        .iter()
        .filter_map(|b| {
            let n = b.ok + b.miss + b.client + b.server;
            let span = (b.t_ms + p.bin_ms).min(end) - b.t_ms;
            (n > 0 && b.mean_in_flight > 0.0 && span > 0.0)
                .then_some((b.mean_in_flight, n as f64 * 1000.0 / span))
        })
        .collect();
    let slices = points.len();
    if slices < LEAST {
        return None;
    }
    let mut by = points.clone();
    by.sort_by(|a, b| a.0.total_cmp(&b.0));
    let third = (slices / 3).max(1);
    let (lo, hi) = (&by[..third], &by[slices - third..]);
    let xr = median(hi.iter().map(|q| q.0).collect())
        / median(lo.iter().map(|q| q.0).collect()).max(1e-9);
    let round = |v: f64| (v * 10.0).round() / 10.0;
    if xr < 1.5 {
        return Some(AtOnce {
            reading: "narrow",
            from: Some(round(median(points.iter().map(|q| q.0).collect()))),
            rate: None,
            slices,
        });
    }
    let level = median(hi.iter().map(|q| q.1).collect());
    let yr = level / median(lo.iter().map(|q| q.1).collect()).max(1e-9);
    // grew three quarters as fast as what was in flight: rose with it
    if yr >= 0.75 * xr {
        return Some(AtOnce {
            reading: "rises",
            from: None,
            rate: None,
            slices,
        });
    }
    let knee = by
        .iter()
        .find(|q| q.1 >= 0.9 * level)
        .map_or_else(|| median(hi.iter().map(|q| q.0).collect()), |q| q.0);
    Some(AtOnce {
        reading: "flat",
        from: Some(round(knee)),
        rate: Some(round(level)),
        slices,
    })
}

/// What a run limited by its client's concurrency was offered
/// ([`Limit::fixes`](crate::depth::Limit)), kept with its program
/// ([`crate::fixloop::Recent::pool`]) and written in its next run's header
/// ([`crate::run::RunHeader::pool_before`]) as `sonde run` read it when it
/// began, so that run says the same whenever it is read (39.0).
#[derive(Debug, Clone, PartialEq, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tried {
    /// Its most at once.
    pub at_once: usize,
    /// Its time as runs are compared by it ([`crate::run::compared_ms`]).
    pub ms: f64,
    /// A larger pool was offered (`obs.pool`); false: more at once was said
    /// not to help (`flat`, or the store the limit).
    pub offered: bool,
    /// Its requests (41.0; none kept before): a run of another number of
    /// requests is not judged by its time.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub requests: usize,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

/// [`Tried`] of a run analysed: none unless its requests queued for the
/// client's pool ([`crate::depth::Limit::queued_at`]: `concurrency`, or the
/// store's limit a larger pool was read not to help). `ms` is filled where
/// the run's compared time is known.
pub fn tried(
    limit: Option<&crate::depth::Limit>,
    found: &[crate::episode::Observation],
) -> Option<Tried> {
    let at_once = limit?.queued_at?;
    Some(Tried {
        at_once,
        ms: 0.0,
        offered: found.iter().any(|o| o.identity == IDENTITY),
        requests: 0,
    })
}

/// How a run queued for its client's pool is judged against the run
/// before's ([`Tried`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Judged {
    /// Offer a larger pool.
    Offer,
    /// Not: more at once was read not to help (`flat`), or was said not to
    /// in the run before and this run cannot tell (`narrow`): held, so
    /// identical runs do not come and go between the two.
    Not,
    /// The run before was offered a larger pool, this run had one
    /// (`at_once` was the run before's) and was no faster (`ms` was its
    /// time): the store is the limit, not the pool.
    Store { at_once: usize, ms: f64 },
}

/// A run's pool judged: no faster by a tenth with a quarter more at once
/// than the run before that was offered a larger pool is the store's limit
/// (38.0 offered twice the pool each run, 4 → 128, and the time never
/// moved); a reading that more at once did not help holds until one says
/// it did (38.0: identical runs read `flat` and `narrow` by turns, and the
/// finding came and went with them), or until a quarter more at once than
/// the run held to is faster by a tenth: more at once got more done
/// across the two runs, read as `rises` would be (41.0: a run 46% faster
/// with twice the pool still said "a larger pool will not help"). Two runs
/// are judged by their times only when they sent about as many requests
/// (a tenth): 40.0 read a run that did twice the work in the same time
/// with twice the pool as "no faster".
pub(crate) fn judged(
    at_once: Option<&AtOnce>,
    peak: usize,
    now_ms: f64,
    now_requests: usize,
    before: Option<&Tried>,
) -> Judged {
    let reading = at_once.map(|a| a.reading);
    // (a run before kept with no count, before 41.0, is taken as alike)
    let alike = |b: &Tried| {
        b.requests == 0 || now_requests.abs_diff(b.requests) * 10 <= b.requests.max(now_requests)
    };
    let more = |b: &Tried| peak > b.at_once && peak * 4 >= b.at_once * 5 && b.ms > 0.0 && alike(b);
    if let Some(b) = before.filter(|b| b.offered)
        && more(b)
        && now_ms > 0.9 * b.ms
    {
        return Judged::Store {
            at_once: b.at_once,
            ms: b.ms,
        };
    }
    if let Some(b) = before.filter(|b| !b.offered)
        && more(b)
        && now_ms < 0.9 * b.ms
        && reading != Some("flat")
    {
        return Judged::Offer;
    }
    match reading {
        Some("flat") => Judged::Not,
        Some("rises") => Judged::Offer,
        _ if before.is_some_and(|b| !b.offered) => Judged::Not,
        _ => Judged::Offer,
    }
}

/// The pool to give a client whose most at once was `peak`: twice it,
/// DuckDB's most (256) at most.
fn larger(peak: usize) -> usize {
    (peak * 2).clamp(8, 256)
}

fn code(sdk: &'static str, code: String, setting: Option<Setting>) -> Fix {
    Fix {
        sdk,
        code: Cow::Owned(code),
        setting,
    }
}

/// DuckDB's settings for more at once: 2.0's async I/O
/// ([configuration](https://duckdb.org/docs/2.0/configuration/overview.html):
/// `http_client_pool_capacity`, `async_threads`, both 256 at most,
/// `async_threads` 4 × cores by default; `read_ahead_depth` is as far as
/// memory allows already), or, before 2.0, its threads (a request each).
fn duckdb(version: Option<&str>, peak: usize) -> Fix {
    let n = larger(peak);
    let major = version.and_then(|v| {
        v.trim_start_matches('v')
            .split('.')
            .next()?
            .parse::<u32>()
            .ok()
    });
    if major.is_some_and(|m| m < 2) {
        return code(
            "config",
            format!(
                "-- DuckDB before 2.0 sends a request a thread: {peak} at once queued; give it more threads (or 2.0, whose async I/O keeps many in flight)\nSET threads = {n};"
            ),
            Some(setting("threads", n)),
        );
    }
    // async_threads is 4 × cores by default (256 at most): never set
    // lower than that (38.0 set 20 on 8 cores, where it was 32)
    code(
        "config",
        format!(
            "-- DuckDB's requests queued at {peak} at once: let it keep more in flight (DuckDB 2.0)\nSET http_client_pool_capacity = {n};\n-- async_threads is 4 × cores by default: only on fewer than {cores} cores, raise it to {n}\n-- SET async_threads = {n};",
            cores = n.div_ceil(4)
        ),
        Some(setting("http_client_pool_capacity", n)),
    )
}

fn setting(key: &str, n: usize) -> Setting {
    Setting {
        engine: "DuckDB".into(),
        key: key.into(),
        value: n.to_string(),
        at: None,
        also: Vec::new(),
    }
}

/// Each SDK's pool, larger: boto3's `max_pool_connections` (10 by
/// default), the Java v2 async client's `maxConcurrency` (50), JS v3's
/// agent's `maxSockets` (50), Go v2's `MaxIdleConnsPerHost` (10 kept open
/// of what it opens).
fn sdks(peak: usize) -> [Fix; 5] {
    let n = larger(peak);
    [
        code(
            "python",
            format!(
                "# requests queued for the client's pool ({peak} at once): give it more connections, and as many threads to use them\nimport boto3\nfrom botocore.config import Config\n\ns3 = boto3.client(\"s3\", config=Config(max_pool_connections={n}))"
            ),
            None,
        ),
        code(
            crate::fixes::ASYNCIO,
            format!(
                "# requests queued for the client's pool ({peak} at once): give it more connections, and as many tasks to use them\nfrom aiobotocore.config import AioConfig\nfrom aiobotocore.session import get_session\n\nasync with get_session().create_client(\"s3\", config=AioConfig(max_pool_connections={n})) as s3:\n    pass  # the program's calls"
            ),
            None,
        ),
        code(
            "java",
            format!(
                "// requests queued for the client's pool ({peak} at once): let the async client keep more in flight\n// (the sync client: ApacheHttpClient.builder().maxConnections({n}))\nS3AsyncClient s3 = S3AsyncClient.builder()\n    .httpClientBuilder(NettyNioAsyncHttpClient.builder().maxConcurrency({n}))\n    .build();"
            ),
            None,
        ),
        code(
            "js",
            format!(
                "// requests queued for the client's sockets ({peak} at once): let it open more\nimport {{ S3Client }} from \"@aws-sdk/client-s3\";\nimport {{ NodeHttpHandler }} from \"@smithy/node-http-handler\";\nimport {{ Agent }} from \"node:https\";\n\nconst s3 = new S3Client({{\n  requestHandler: new NodeHttpHandler({{ httpsAgent: new Agent({{ keepAlive: true, maxSockets: {n} }}) }}),\n}});"
            ),
            None,
        ),
        code(
            "go",
            format!(
                "// requests queued for the client's connections ({peak} at once): keep more open to the store\ncfg, err := config.LoadDefaultConfig(ctx, config.WithHTTPClient(\n\tawshttp.NewBuildableClient().WithTransportOptions(func(t *http.Transport) {{\n\t\tt.MaxIdleConnsPerHost = {n}\n\t}}),\n))"
            ),
            None,
        ),
    ]
}

/// What lets a client limited by its concurrency keep more at once, unless
/// more at once did not buy more (`flat`): DuckDB's settings where its
/// requests are DuckDB's (an engine: no SDK code of the user's), else each
/// SDK's pool, the run's own SDK first.
pub fn fixes(records: &[Record], at_once: Option<&AtOnce>, peak: usize) -> Vec<Fix> {
    if at_once.is_some_and(|a| a.reading == "flat") {
        return Vec::new();
    }
    let sdk = sonde_proxy::callers::sdk_of(records);
    let rs: Vec<&Record> = records
        .iter()
        .step_by((records.len() / 4096).max(1))
        .collect();
    let engine = crate::engines::engine_of(&rs, &[]);
    if engine.tool == Some(Tool::DuckDB) {
        let version = sdk
            .as_deref()
            .and_then(|s| s.strip_prefix("duckdb "))
            .filter(|v| {
                v.chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_digit() || c == 'v')
            });
        return vec![duckdb(version, peak)];
    }
    if engine.is_some() {
        // another engine's pool is its own setting, not an SDK's
        return Vec::new();
    }
    let mut out = sdks(peak).to_vec();
    if let Some(lang) = sdk.as_deref().and_then(crate::fixes::language) {
        out.sort_by_key(|f| f.sdk != lang);
    }
    out
}

/// The identity of [`finding`]: one a program, whatever its pool.
pub const IDENTITY: &str = "obs.pool";

/// A run limited by its client's pool as a finding and a diagnosis of its
/// own (`obs.pool`), carrying [`fixes`]: what an agent following the plan
/// reaches. What it saves is modelled from what more at once bought: `rises`,
/// half the time the pool was full, were the store to keep up with twice
/// as many (the fixes' pool); otherwise not known (none said, 0). Of the
/// run's timing alone: `check` fails no run for it
/// ([`crate::program::by_time_alone`]). None but for `concurrency` with fixes.
pub fn finding(
    limit: &crate::depth::Limit,
    records: &[Record],
) -> Option<(crate::episode::Observation, crate::fixes::Diagnosis)> {
    use crate::phrase::p;
    if limit.kind != "concurrency" || limit.fixes.is_empty() {
        return None;
    }
    let peak = limit
        .phrases
        .first()
        .and_then(|ph| ph.args.get("k"))
        .map(|k| k.to_string())
        .unwrap_or_default();
    let rises = limit.at_once.as_ref().is_some_and(|a| a.reading == "rises");
    let phrases = vec![p(
        if rises { "obs.pool" } else { "obs.pool.untold" },
        &[("k", peak)],
    )];
    let saves_ms = if rises {
        (limit.queued_ms / 2.0 * 10.0).round() / 10.0
    } else {
        0.0
    };
    let saving = if saves_ms > 0.0 && limit.wall_ms > 0.0 {
        let pct = (saves_ms * 100.0 / limit.wall_ms).round().clamp(1.0, 100.0) as usize;
        p(
            "obs.pool.saves",
            &[
                ("time", sonde_fmt::duration(saves_ms)),
                ("wall", sonde_fmt::duration(limit.wall_ms)),
                ("pct", pct.to_string()),
            ],
        )
    } else {
        p("obs.pool.unknown", &[])
    };
    let o = crate::episode::Observation {
        level: "info",
        text: crate::phrase::en(&phrases),
        phrases,
        episodes: Vec::new(),
        impact: records.len(),
        saving: Some(saving.clone()),
        saving_text: Some(saving.en()),
        saves_requests: 0,
        saves_ms,
        saves_bytes: 0,
        saved_ids: Vec::new(),
        kept_ids: Vec::new(),
        keeps_bytes: false,
        timed_ids: Vec::new(),
        fixes: limit.fixes.clone(),
        mend: None,
        callers: Vec::new(),
        sdk: sonde_proxy::callers::sdk_of(records),
        identity: IDENTITY.into(),
        kind: IDENTITY.into(),
        seen: None,
        needs: None,
        evidence: None,
        saves_cost: 0.0,
        expected: None,
        simulated: None,
        planned: None,
        near_threshold: true,
        hold_only: false,
    };
    let d = crate::fixes::Diagnosis {
        id: crate::fixes::diagnosis_id(&[IDENTITY]),
        findings: Vec::new(),
        identities: Vec::new(),
        level: "info",
        serial: None,
        moot: false,
        work_ms: 0.0,
        saves_ms,
        saves_cost: 0.0,
        saves_requests: 0,
        basis: (saves_ms > 0.0).then_some(crate::depth::MODELLED),
        simulated: None,
        saving_text: saving.en(),
        saving: vec![saving],
        rest: None,
        at_once: None,
    };
    Some((o, d))
}

/// What limited a run ([`crate::depth::limit`]) and, queued for its
/// client's pool, its [`finding`]: made one way for a run analysed and for
/// the run before it compared ([`crate::profile::Run::analysed`]), so two
/// runs alike both have it (38.0: the run before had none, and the run's
/// own read new).
pub(crate) fn of_run(
    records: &[Record],
    reckoning: &crate::fixes::Reckoning,
    summary: &crate::summary::Summary,
    header: &crate::run::RunHeader,
) -> (
    Option<crate::depth::Limit>,
    Option<(crate::episode::Observation, crate::fixes::Diagnosis)>,
) {
    let limit = crate::depth::limit(
        records,
        &reckoning.waits,
        reckoning.orders.as_ref(),
        reckoning.profile,
        summary,
        header,
    );
    let found = limit.as_ref().and_then(|l| finding(l, records));
    (limit, found)
}

/// [`finding`]'s, put in the plan: after what is wrong and what saves more
/// time, before what saves less (with its saving not known, last).
pub(crate) fn into_plan(
    (o, d): (crate::episode::Observation, crate::fixes::Diagnosis),
    diagnoses: &mut Vec<crate::fixes::Diagnosis>,
    findings: &mut Vec<crate::episode::Observation>,
) {
    let mut all: Vec<(crate::fixes::Diagnosis, Vec<usize>)> = std::mem::take(diagnoses)
        .into_iter()
        .map(|d| {
            let g = d.findings.clone();
            (d, g)
        })
        .collect();
    let at = all
        .iter()
        .position(|(e, g)| {
            let wrong = g
                .first()
                .is_some_and(|&i| crate::fixes::wrong(&findings[i]));
            !wrong && d.saves_ms > 0.0 && e.saves_ms < d.saves_ms
        })
        .unwrap_or(all.len());
    all.insert(at, (d, vec![findings.len()]));
    findings.push(o);
    *diagnoses = crate::fixes::in_order(all, findings);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::Bin;

    fn profile(slices: &[(f64, usize)]) -> Profile {
        let mut p = crate::profile::profile(&[], &Default::default());
        p.bin_ms = 1000.0;
        p.wall_ms = slices.len() as f64 * 1000.0;
        p.rate = slices
            .iter()
            .enumerate()
            .map(|(i, &(x, n))| Bin {
                t_ms: i as f64 * 1000.0,
                ok: n,
                mean_in_flight: x,
                miss: 0,
                client: 0,
                server: 0,
                p50_ms: 0.0,
                p95_ms: 0.0,
                p99_ms: 0.0,
                throttled: 0,
                bytes_up: 0,
                bytes_down: 0,
                requests_cost: 0.0,
                transfer_cost: 0.0,
                storage_cost: 0.0,
            })
            .collect();
        p
    }

    #[test]
    fn more_at_once_that_got_more_done_rises() {
        // twice as many in flight, twice the requests a second
        let p = profile(&[
            (4.0, 40),
            (4.0, 41),
            (8.0, 80),
            (8.0, 82),
            (16.0, 160),
            (16.0, 158),
        ]);
        let a = at_once(&p).unwrap();
        assert_eq!(a.reading, "rises", "{a:?}");
        assert_eq!(a.slices, 6);
    }

    #[test]
    fn more_at_once_that_did_not_is_flat_from_its_knee() {
        let p = profile(&[
            (4.0, 40),
            (4.0, 40),
            (8.0, 80),
            (8.0, 80),
            (16.0, 82),
            (16.0, 81),
        ]);
        let a = at_once(&p).unwrap();
        assert_eq!(a.reading, "flat", "{a:?}");
        assert_eq!(a.from, Some(8.0));
        assert_eq!(a.rate, Some(81.0));
    }

    #[test]
    fn about_as_many_at_once_throughout_is_narrow_and_few_slices_none() {
        let p = profile(&[
            (16.0, 40),
            (16.0, 41),
            (15.0, 80),
            (16.0, 82),
            (16.0, 160),
            (17.0, 158),
        ]);
        let a = at_once(&p).unwrap();
        assert_eq!((a.reading, a.from), ("narrow", Some(16.0)));
        assert_eq!(at_once(&profile(&[(4.0, 40), (16.0, 160)])), None);
        // a run written before 37.0: no mean in flight a slice
        assert_eq!(at_once(&profile(&[(0.0, 40); 8])), None);
    }

    fn sent_by(ua: &str) -> Vec<Record> {
        let mut r = Record::default();
        r.lists_mut()
            .request_headers
            .push(reqlog::Header::new("user-agent", ua));
        vec![r; 3]
    }

    #[test]
    fn a_pool_is_made_larger_in_the_runs_own_sdk_first_or_duckdbs_settings() {
        let rises = AtOnce {
            reading: "rises",
            from: None,
            rate: None,
            slices: 9,
        };
        let go = fixes(&sent_by("aws-sdk-go-v2/1.30.0 os/linux"), Some(&rises), 10);
        assert_eq!(
            go.iter().map(|f| f.sdk).collect::<Vec<_>>(),
            ["go", "python", "python-asyncio", "java", "js"]
        );
        assert!(
            go[0].code.contains("MaxIdleConnsPerHost = 20"),
            "{}",
            go[0].code
        );
        let py = fixes(
            &sent_by("Boto3/1.44.2 md/Botocore#1.44.2 Botocore/1.44.2"),
            None,
            10,
        );
        assert!(
            py[0].code.contains("max_pool_connections=20"),
            "{}",
            py[0].code
        );
        let ddb = fixes(
            &sent_by("duckdb/v2.0.1(linux_amd64) python/3.13"),
            Some(&rises),
            16,
        );
        assert_eq!(ddb.len(), 1);
        assert!(
            ddb[0].code.contains("SET http_client_pool_capacity = 32;"),
            "{}",
            ddb[0].code
        );
        // async_threads (4 × cores by default) is never set lower than
        // that, and read_ahead_depth is the default already (39.0)
        assert!(
            ddb[0]
                .code
                .contains("only on fewer than 8 cores, raise it to 32\n-- SET async_threads = 32;"),
            "{}",
            ddb[0].code
        );
        assert!(!ddb[0].code.contains("read_ahead_depth"));
        assert!(
            !ddb[0]
                .code
                .lines()
                .any(|l| l.starts_with("SET async_threads"))
        );
        assert_eq!(
            ddb[0].setting.as_ref().unwrap().key,
            "http_client_pool_capacity"
        );
        let old = fixes(
            &sent_by("duckdb/v1.3.2(linux_amd64) python/3.12"),
            Some(&rises),
            16,
        );
        assert!(old[0].code.contains("SET threads = 32;"), "{}", old[0].code);
        // more at once bought nothing more: no larger pool
        let flat = AtOnce {
            reading: "flat",
            from: Some(8.0),
            rate: Some(80.0),
            slices: 9,
        };
        assert!(fixes(&sent_by("Boto3/1.44.2"), Some(&flat), 10).is_empty());
    }

    #[test]
    fn a_pool_said_not_to_help_is_held_and_a_larger_one_no_faster_is_the_stores_limit() {
        let at = |reading| AtOnce {
            reading,
            from: Some(31.0),
            rate: None,
            slices: 40,
        };
        let tried = |at_once, ms, offered| Tried {
            at_once,
            ms,
            offered,
            requests: 0,
        };
        let judged = |a: Option<&AtOnce>, peak, ms, b: Option<&Tried>| judged(a, peak, ms, 600, b);
        use Judged::*;
        // the first run: narrow is tried, flat is not
        assert_eq!(judged(Some(&at("narrow")), 32, 900.0, None), Offer);
        assert_eq!(judged(None, 32, 900.0, None), Offer);
        assert_eq!(judged(Some(&at("flat")), 32, 900.0, None), Not);
        // identical runs reading flat and narrow by turns: held at none
        let flat = tried(32, 900.0, false);
        assert_eq!(judged(Some(&at("narrow")), 32, 905.0, Some(&flat)), Not);
        assert_eq!(judged(Some(&at("flat")), 32, 905.0, Some(&flat)), Not);
        // until more at once is read to get more done
        assert_eq!(judged(Some(&at("rises")), 32, 905.0, Some(&flat)), Offer);
        // offered 16 → 32, and the run as slow: the store
        let offered = tried(16, 1500.0, true);
        assert_eq!(
            judged(Some(&at("narrow")), 32, 1480.0, Some(&offered)),
            Store {
                at_once: 16,
                ms: 1500.0
            }
        );
        // a larger pool that made it faster: offered again
        assert_eq!(
            judged(Some(&at("narrow")), 32, 900.0, Some(&offered)),
            Offer
        );
        // the same pool again (the fix not made): offered again
        assert_eq!(
            judged(Some(&at("narrow")), 16, 1500.0, Some(&offered)),
            Offer
        );
    }

    /// eval41 A2: held at 16 ("a larger pool will not help"), a run with 32
    /// at once 46% faster still said it; and a run with twice the pool that
    /// did twice the work in the same time read "no faster: the store".
    #[test]
    fn a_larger_pool_that_was_faster_reopens_and_more_work_is_not_judged_by_time() {
        use Judged::*;
        let held = Tried {
            at_once: 16,
            ms: 3780.0,
            offered: false,
            requests: 600,
        };
        let narrow = AtOnce {
            reading: "narrow",
            from: Some(30.0),
            rate: None,
            slices: 40,
        };
        assert_eq!(judged(Some(&narrow), 32, 2020.0, 600, Some(&held)), Offer);
        // as fast: held
        assert_eq!(judged(Some(&narrow), 32, 3700.0, 600, Some(&held)), Not);
        // read flat in the run itself: held
        let flat = AtOnce {
            reading: "flat",
            ..narrow.clone()
        };
        assert_eq!(judged(Some(&flat), 32, 2020.0, 600, Some(&held)), Not);
        // offered at 8 for 300 requests; 16 at once did 600 in as long
        let offered = Tried {
            at_once: 8,
            ms: 3940.0,
            offered: true,
            requests: 300,
        };
        assert_eq!(
            judged(Some(&narrow), 16, 3910.0, 600, Some(&offered)),
            Offer
        );
        // as many requests, as slow: the store
        assert_eq!(
            judged(Some(&narrow), 16, 3910.0, 310, Some(&offered)),
            Store {
                at_once: 8,
                ms: 3940.0
            }
        );
    }

    fn limit(reading: Option<&'static str>, fixes: Vec<Fix>) -> crate::depth::Limit {
        let ph = crate::phrase::p("limit.concurrency", &[("k", "16".to_string())]);
        crate::depth::Limit {
            kind: "concurrency",
            share: 0.8,
            ms: 800.0,
            wall_ms: 1000.0,
            second: None,
            why: None,
            parts: Default::default(),
            basis: crate::depth::DERIVED,
            text: String::new(),
            phrases: vec![ph],
            at_once: reading.map(|reading| AtOnce {
                reading,
                from: None,
                rate: None,
                slices: 9,
            }),
            fixes,
            queued_ms: 600.0,
            queued_at: Some(16),
        }
    }

    #[test]
    fn a_pool_is_a_finding_whose_saving_is_modelled_only_when_more_at_once_got_more_done() {
        let rs = sent_by("Boto3/1.44.2");
        let fixes = sdks(16).to_vec();
        let (o, d) = finding(&limit(Some("rises"), fixes.clone()), &rs).unwrap();
        assert_eq!(
            (o.kind.as_str(), o.identity.as_str()),
            ("obs.pool", "obs.pool")
        );
        assert_eq!(o.phrases[0].key, "obs.pool");
        assert!(o.near_threshold && crate::program::by_time_alone(&o));
        // half the time the pool was full
        assert_eq!((d.saves_ms, d.basis), (300.0, Some(crate::depth::MODELLED)));
        assert_eq!(o.fixes, fixes);
        // too little change to tell: tried, its saving not known
        let (o, d) = finding(&limit(Some("narrow"), fixes.clone()), &rs).unwrap();
        assert_eq!(o.phrases[0].key, "obs.pool.untold");
        assert_eq!((d.saves_ms, d.basis), (0.0, None));
        assert_eq!(d.saving[0].key, "obs.pool.unknown");
        // no fix (flat, another engine): none
        assert!(finding(&limit(Some("flat"), Vec::new()), &rs).is_none());
    }

    #[test]
    fn a_pool_goes_in_the_plan_by_what_it_saves() {
        let rs = sent_by("Boto3/1.44.2");
        let other = |ms: f64, level: &'static str| {
            let (mut o, mut d) = finding(&limit(Some("rises"), sdks(16).to_vec()), &rs).unwrap();
            (o.level, o.identity, o.saves_ms, d.saves_ms) =
                (level, format!("obs.other{ms}"), ms, ms);
            (o, d)
        };
        let mut findings = Vec::new();
        let mut plan = Vec::new();
        for (o, d) in [
            other(0.0, "warn"),
            other(500.0, "info"),
            other(100.0, "info"),
        ] {
            into_plan_last(o, d, &mut plan, &mut findings);
        }
        into_plan(
            finding(&limit(Some("rises"), sdks(16).to_vec()), &rs).unwrap(),
            &mut plan,
            &mut findings,
        );
        let ids: Vec<&str> = plan.iter().map(|d| d.identities[0].as_str()).collect();
        assert_eq!(
            ids,
            ["obs.other0", "obs.other500", "obs.pool", "obs.other100"]
        );
        // its saving not known: last
        into_plan(
            finding(&limit(None, sdks(16).to_vec()), &rs).unwrap(),
            &mut plan,
            &mut findings,
        );
        assert_eq!(plan.last().unwrap().identities[0], "obs.pool");
    }

    fn into_plan_last(
        o: crate::episode::Observation,
        d: crate::fixes::Diagnosis,
        plan: &mut Vec<crate::fixes::Diagnosis>,
        findings: &mut Vec<crate::episode::Observation>,
    ) {
        let mut all: Vec<_> = std::mem::take(plan)
            .into_iter()
            .map(|d| {
                let g = d.findings.clone();
                (d, g)
            })
            .collect();
        all.push((d, vec![findings.len()]));
        findings.push(o);
        *plan = crate::fixes::in_order(all, findings);
    }
}
