//! What a run amounts to: counts, bytes, time, and per operation.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use reqlog::Record;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpStats {
    pub kind: String,
    pub count: u64,
    pub errors: u64,
    pub misses: u64,
    /// The share of its requests that failed, 0 to 1.
    pub error_share: f64,
    pub bytes_up: u64,
    pub bytes_down: u64,
    pub p50_ms: f64,
    pub p95_ms: f64,
    pub p99_ms: f64,
    pub max_ms: f64,
    /// Fewer than [`FEW`] requests: its percentiles are of too few to tell
    /// apart, and are shown as such.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub few: bool,
}

/// Requests below which an operation's percentiles say little.
pub const FEW: u64 = 20;

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub requests: u64,
    /// Failed requests: 4xx and 5xx except misses, and transport errors.
    pub errors: u64,
    /// GET and HEAD answered 404: lookups that found nothing. Stores probe
    /// for keys this way, so they are not failures.
    pub misses: u64,
    /// Refused by the proxy's policy (also counted in `errors`).
    pub refused: u64,
    /// From the first request to the end of the last one, in seconds.
    pub seconds: f64,
    /// The program's time, from its start to its exit, when sonde ran it
    /// (34.7.0 on), and how much of it came before its first request.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub program_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before_first_ms: Option<f64>,
    pub bytes_up: u64,
    pub bytes_down: u64,
    /// Each kind of request, busiest first.
    #[serde(rename = "kinds")]
    pub operations: Vec<OpStats>,
    /// Error responses by status and S3 code, most frequent first.
    pub error_codes: Vec<(String, u64)>,
    /// The first requests the recording's policy refused (of [`Self::refused`]):
    /// what a summary names, with the policy and the flag that lifts it.
    #[serde(skip)]
    pub refusals: Vec<Refusal>,
}

/// Where a run's time went: the program's own (no request in flight), the
/// round trips to the store (a request in flight), and of those the bytes
/// moving, when they are most of it. What a reading opens with.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TimeAccount {
    /// From the first request to the end of the last one.
    pub wall_ms: f64,
    /// The program's own work: no request in flight, or one that waited for
    /// the program (its body to come, its answer to be taken: 52.0).
    pub own_ms: f64,
    /// Of it, the last.
    #[serde(skip_serializing_if = "is_zero_ms")]
    pub own_in_ms: f64,
    /// With a request in flight, S3's: not a request a trial's fault held
    /// or answered (`injected_ms`).
    pub waiting_ms: f64,
    /// With only requests a trial's fault held or answered in flight: sonde's
    /// time, not S3's nor the program's.
    #[serde(skip_serializing_if = "is_zero_ms")]
    pub injected_ms: f64,
    /// With no request in flight, an SDK waiting to send a call that was
    /// throttled or failed again (41.0: it was the program's own work).
    #[serde(skip_serializing_if = "is_zero_ms")]
    pub backoff_ms: f64,
    pub requests: u64,
    pub median_ms: f64,
    /// Bytes moved, up and down …
    pub bytes: u64,
    /// … and the part of the waiting spent moving them (after the first
    /// byte), when the store says when that came.
    pub transfer_ms: f64,
    /// What most of the time went to: `program`, `requests` or `bytes`.
    pub most: &'static str,
    /// Its times say little (the built-in demo store's): indicative only.
    pub indicative: bool,
    pub phrases: Vec<crate::phrase::Phrase>,
    pub text: String,
}

fn is_zero_ms(v: &f64) -> bool {
    *v == 0.0
}

/// Whether a run's times say little: the built-in demo store's, in sonde's
/// own process (`run --demo` says they are not meaningful), but not where
/// each answer was held as long as a region's (`--latency`). Its findings of
/// time alone are no warnings, and its plan is not ranked by time
/// ([`crate::fixes::Reckoning::on`]).
pub fn indicative(header: &crate::run::RunHeader) -> bool {
    header.endpoint == "demo" && header.latency_ms.is_none()
}

/// What a run's time account and what limits it ([`crate::depth::limit`])
/// say once between them: the program's own work on the limit's line,
/// when it is what limits the run, not again on the time account's; that
/// the demo store's times are indicative on the time account's line alone.
pub fn said_once(time: &mut Option<TimeAccount>, limit: &mut Option<crate::depth::Limit>) {
    let (Some(t), Some(l)) = (time.as_mut(), limit.as_mut()) else {
        return;
    };
    if l.kind == "program" && t.phrases.iter().any(|p| p.key == "time.program") {
        t.phrases.retain(|p| p.key != "time.program");
        t.text = crate::phrase::en(&t.phrases);
    }
    if t.indicative && l.phrases.iter().any(|p| p.key == "time.indicative") {
        l.phrases.retain(|p| p.key != "time.indicative");
        l.text = crate::phrase::en(&l.phrases);
    }
}

/// The time account of a program's run ([`TimeAccount`]); none for an
/// imported log, a replay or a recording with no command (`run --listen`:
/// its idle time is no program's own), or when it sent nothing.
pub fn time_account(
    records: &[Record],
    summary: &Summary,
    profile: &crate::profile::Profile,
    header: &crate::run::RunHeader,
) -> Option<TimeAccount> {
    use crate::phrase::{p, plural};
    // (a log's, a replay's or a standing endpoint's time is no program's own)
    let program = header.command.as_deref().is_some_and(|c| {
        !c.starts_with("replay of ")
            && !c.starts_with("imported from ")
            && !c.starts_with(crate::program::LOGS_OF)
    });
    if !program || header.whole_seconds || records.is_empty() || profile.in_flight_ms <= 0.0 {
        return None;
    }
    let time = sonde_fmt::duration;
    // the program's time where sonde ran it, else the requests' span, named so
    let wall_ms = crate::profile::run_ms(summary.program_ms, profile);
    // an SDK waiting between the attempts of one call is not the program's
    // own work (41.0)
    let backoff_ms = {
        let (throttled, failed) = crate::depth::backoff_ms(records);
        (throttled + failed).min((wall_ms - profile.in_flight_ms).max(0.0))
    };
    let waits = crate::profile::waits_ms(records);
    let own_in_ms = crate::profile::program_in_ms(records.iter().zip(&waits));
    let own_ms = wall_ms - profile.in_flight_ms - backoff_ms + own_in_ms;
    // a trial's held or answered requests: sonde's time, where no other was in flight
    let injected = |r: &&Record| r.rare().injected.is_some();
    let injected_ms = match records.iter().any(|r| injected(&r)) {
        true => {
            profile.in_flight_ms
                - crate::profile::in_flight_ms_of(records.iter().filter(|r| !injected(r)))
        }
        false => 0.0,
    };
    let waiting_ms = (profile.in_flight_ms - injected_ms - own_in_ms).max(0.0);
    let transfer_ms = waiting_ms * moving_share(records, &waits);
    let most = if own_ms > waiting_ms + backoff_ms {
        "program"
    } else if transfer_ms * 2.0 > waiting_ms {
        "bytes"
    } else {
        "requests"
    };
    let pct = |v: f64| ((v * 100.0 / wall_ms).round() as usize).to_string();
    let n = summary.requests;
    let bytes = summary.bytes_up + summary.bytes_down;
    let mut phrases = vec![p(
        if summary.program_ms.is_some() {
            "time.account"
        } else {
            "time.account.span"
        },
        &[
            ("wall", time(wall_ms)),
            ("own", time(own_ms)),
            ("ownPct", pct(own_ms)),
            ("waiting", time(waiting_ms)),
            ("n", n.to_string()),
            ("s", plural(n as usize)),
            ("median", time(profile.p50_ms)),
        ],
    )];
    // starting up before its first request, when that is much of it
    if let Some(before) = summary.before_first_ms
        && before >= 100.0
        && before >= wall_ms * 0.1
    {
        phrases.push(p("time.before", &[("time", time(before))]));
    }
    match most {
        "program" => phrases.push(p("time.program", &[])),
        "bytes" => phrases.push(p(
            "time.bytes",
            &[
                ("size", sonde_fmt::bytes(bytes)),
                ("time", time(transfer_ms)),
            ],
        )),
        _ => {}
    }
    if backoff_ms >= 1.0 && backoff_ms >= wall_ms * 0.05 {
        phrases.push(p("time.backoff", &[("time", time(backoff_ms))]));
    }
    // (a fault answered at once is a fraction of a millisecond: noise, not a share worth a sentence)
    if injected_ms >= 1.0 && injected_ms >= wall_ms * 0.05 {
        phrases.push(p("time.injected", &[("time", time(injected_ms))]));
    }
    let indicative = indicative(header);
    if indicative {
        phrases.push(p("time.indicative", &[]));
    }
    Some(TimeAccount {
        wall_ms,
        own_ms,
        own_in_ms,
        waiting_ms,
        injected_ms,
        backoff_ms,
        requests: n,
        median_ms: profile.p50_ms,
        bytes,
        transfer_ms,
        most,
        indicative,
        text: crate::phrase::en(&phrases),
        phrases,
    })
}

/// The share of the waiting for the store spent moving bytes (after a request's first
/// byte), 0 to 1: each request's part of the waiting
/// ([`crate::profile::waits_ms`]: a moment with eight in flight is an eighth
/// each's) times the share of its own time after its first byte, over the
/// parts of the requests whose first byte is known. Never their summed
/// times: eight bodies moving at once for 720 ms are 720 ms of the run, not
/// 5.8 s of it. A request a trial's fault held or answered is sonde's, and
/// not counted.
fn moving_share(records: &[Record], waits: &[f64]) -> f64 {
    let known = |r: &Record| {
        r.latency_ms > 0.0 && r.rare().injected.is_none() && r.first_byte_ms.get().is_some()
    };
    if !records.iter().any(known) {
        return 0.0;
    }
    let (mut moving, mut all) = (0.0, 0.0);
    for (r, w) in records.iter().zip(waits).filter(|(r, _)| known(r)) {
        let s = r.split();
        moving += w * s.transfer / r.latency_ms;
        all += w * (s.store + s.transfer) / r.latency_ms;
    }
    if all > 0.0 { moving / all } else { 0.0 }
}

/// A request the recording's policy refused, as a summary names it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Refusal {
    /// `no-delete`, `read-only`.
    pub policy: String,
    /// The S3 call and what it named: `DeleteObject demo/old/report.csv`.
    pub request: String,
}

/// How many refused requests a summary names.
pub const REFUSALS_NAMED: usize = 3;

fn s3_code(body: &str) -> Option<&str> {
    let start = body.find("<Code>")? + 6;
    let end = body[start..].find("</Code>")? + start;
    Some(&body[start..end])
}

/// Whether a record is a lookup that found nothing (GET or HEAD → 404).
pub fn is_miss(r: &Record) -> bool {
    r.status == Some(404)
        && (r.method == "GET" || r.method == "HEAD")
        // a bucket that is not there is a mistake, not a lookup: a key is
        // looked for, a bucket is named
        && !r
            .rare().error_body
            .as_deref()
            .is_some_and(|b| b.contains("<Code>NoSuchBucket</Code>"))
}

/// Whether a record failed (a miss is not a failure).
pub fn is_failure(r: &Record) -> bool {
    r.is_error() && !is_miss(r)
}

/// Summarizes records in any order.
impl Summary {
    /// The run's time as every line says it: the program's, where sonde
    /// ran it, else from its first request to its last.
    pub fn wall_ms(&self) -> f64 {
        self.program_ms.unwrap_or(self.seconds * 1000.0)
    }
}

/// How long before an import's own requests the first it holds is
/// ([`crate::run::RunHeader::logged_from`]), in ms.
pub fn carried_ms(records: &[Record], header: &crate::run::RunHeader) -> Option<f64> {
    let first = records.iter().map(|r| r.time).min()?;
    let ms = (header.logged_from? - first).num_microseconds()? as f64 / 1000.0;
    (ms > 0.0).then_some(ms)
}

/// [`summarize`], with the program's time from the run's header.
pub fn summarize_run(records: &[Record], header: &crate::run::RunHeader) -> Summary {
    let mut s = summarize(records);
    s.program_ms = header.program_ms;
    s.before_first_ms = header.program_start.and_then(|start| {
        let first = records.iter().map(|r| r.time).min()?;
        Some(((first - start).num_microseconds()? as f64 / 1000.0).max(0.0))
    });
    if let Some(carried) = carried_ms(records, header) {
        s.seconds = (s.seconds - carried / 1000.0).max(0.0);
    }
    s
}

pub fn summarize(records: &[Record]) -> Summary {
    let mut s = Summary::default();
    let mut ops: BTreeMap<&str, (OpStats, Vec<f64>)> = BTreeMap::new();
    let mut codes: BTreeMap<String, u64> = BTreeMap::new();
    let mut first: Option<chrono::DateTime<chrono::Utc>> = None;
    let mut last: Option<chrono::DateTime<chrono::Utc>> = None;
    for r in records {
        s.requests += 1;
        let up = r.request_bytes.get().unwrap_or(0);
        let down = if r.is_error() {
            0
        } else {
            r.response_bytes.get().unwrap_or(0)
        };
        s.bytes_up += up;
        s.bytes_down += down;
        let refused = r
            .response_headers()
            .iter()
            .any(|h| h.name.eq_ignore_ascii_case("x-sonde-proxy"));
        if is_miss(r) {
            s.misses += 1;
        } else if r.is_error() {
            s.errors += 1;
            if refused {
                s.refused += 1;
                if s.refusals.len() < REFUSALS_NAMED {
                    let header = |n: &str| {
                        r.response_headers()
                            .iter()
                            .find(|h| h.name.eq_ignore_ascii_case(n))
                            .map(|h| h.value.to_string())
                    };
                    let target = match (r.bucket.as_deref(), r.key.as_deref()) {
                        (Some(b), Some(k)) => format!(" {b}/{k}"),
                        (Some(b), None) => format!(" {b}"),
                        _ => String::new(),
                    };
                    s.refusals.push(Refusal {
                        policy: header("x-sonde-policy").unwrap_or_default(),
                        request: format!("{}{target}", r.kind),
                    });
                }
            }
            let what = match (r.status, r.rare().error_body.as_deref().and_then(s3_code)) {
                _ if refused => "refused by sonde".to_string(),
                (Some(st), Some(code)) => format!("{st} {code}"),
                (Some(st), None) => st.to_string(),
                (None, _) => "no response".to_string(),
            };
            *codes.entry(what).or_default() += 1;
        }
        let end = r.time + chrono::Duration::microseconds(r.latency_us());
        first = Some(first.map_or(r.time, |f| f.min(r.time)));
        last = Some(last.map_or(end, |l| l.max(end)));
        let e = ops.entry(r.kind.as_str()).or_insert_with(|| {
            (
                OpStats {
                    kind: r.kind.to_string(),
                    ..Default::default()
                },
                Vec::new(),
            )
        });
        e.0.count += 1;
        e.0.errors += u64::from(is_failure(r));
        e.0.misses += u64::from(is_miss(r));
        e.0.bytes_up += up;
        e.0.bytes_down += down;
        // taken as everywhere: never negative, never past a day
        let took = crate::signals::took_ms(r);
        e.0.max_ms = e.0.max_ms.max(took);
        e.1.push(took);
    }
    if let (Some(f), Some(l)) = (first, last) {
        s.seconds = (l - f).num_microseconds().unwrap_or(0) as f64 / 1e6;
    }
    s.operations = ops
        .into_values()
        .map(|(mut o, mut lat)| {
            lat.sort_by(|a, b| a.total_cmp(b));
            o.p50_ms = crate::profile::percentile(&lat, 0.5);
            o.p95_ms = crate::profile::percentile(&lat, 0.95);
            o.p99_ms = crate::profile::percentile(&lat, 0.99);
            o.error_share = o.errors as f64 / o.count.max(1) as f64;
            o.few = o.count < FEW;
            o
        })
        .collect();
    s.operations
        .sort_by(|a, b| b.count.cmp(&a.count).then(a.kind.cmp(&b.kind)));
    s.error_codes = codes.into_iter().collect();
    s.error_codes
        .sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    s
}

/// What a run file holds, counted once and kept in its folder's index
/// ([`crate::index`]): listing runs, and holding a run to an earlier
/// one, read this and never the run whole. It is of one version of the
/// file (its length and the time it was written, taken before it was read):
/// another is counted again.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Counted {
    pub version: u32,
    pub len: u64,
    /// When the file was last written, in ns: as finely as its file system says.
    pub modified_ns: u64,
    pub created: DateTime<Utc>,
    pub endpoint: String,
    #[serde(default)]
    pub command: Option<String>,
    /// The program's name, when it has one, and the key its runs go by.
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub program: Option<String>,
    /// Recorded from a program's own requests (not a replay, an import, a trial).
    pub recording: bool,
    /// The run did not end whole ([`crate::run::RunHeader::incomplete`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub incomplete: bool,
    #[serde(default)]
    pub git: Option<crate::run::GitStamp>,
    pub requests: u64,
    pub errors: u64,
    pub misses: u64,
    pub seconds: f64,
    /// The program's time, start to exit ([`crate::run::RunHeader::program_ms`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program_ms: Option<f64>,
    pub bytes_up: u64,
    pub bytes_down: u64,
    /// Its requests over its time, in [`SHAPE_BINS`] slices.
    pub shape: Vec<u32>,
    /// The client that sent its requests, by their user agents
    /// ([`sonde_proxy::callers::client`]): the one that sent most, and a
    /// second when each sent a tenth of them or more. None known: empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clients: Vec<String>,
    /// The first line in its middle that is no record, and why: `sonde show`
    /// refuses such a file, and the list says so rather than counting what
    /// is around it as a run. (A torn last line is a recording cut
    /// short: not counted, and no fault.)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unreadable: Option<String>,
    /// The figures a baseline and a program's history need, once the
    /// run has been analysed ([`figures`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub figures: Option<Figures>,
}

/// A run's figures, with the prices its cost was reckoned at (other prices:
/// reckoned again) and the warnings it had, as [`crate::profile::finding_identity`] names them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Figures {
    /// The analysis they are of ([`ANALYSIS`]): another reckons them again.
    #[serde(default)]
    pub analysis: String,
    pub prices: crate::profile::RequestPrices,
    pub point: crate::program::RunPoint,
    pub warnings: Vec<String>,
}

pub const COUNTED_VERSION: u32 = 5;

/// The analysis a run's [`Figures`] are of: sonde's version, and a number
/// raised whenever what they hold changes between versions (a finding, a
/// warning, how waiting or cost is reckoned). A test reckons the fixtures'
/// figures and fails, saying so, when they change and this does not.
pub const ANALYSIS: &str = concat!(env!("CARGO_PKG_VERSION"), "+21");
pub const SHAPE_BINS: usize = 24;

/// Removes a run's counts: when the run is removed or replaced.
pub fn forget(run: &std::path::Path) {
    crate::index::set(run, crate::index::Change::NoCounted);
}

/// What of a record's line the counts read: the rest of the line is skipped,
/// not parsed. What a record must have, a line must have to be counted
/// ([`crate::run::RunFile::read`] refuses a line without it).
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
#[allow(dead_code)]
struct CountedLine<'a> {
    id: u64,
    time: DateTime<Utc>,
    endpoint: serde::de::IgnoredAny,
    kind: serde::de::IgnoredAny,
    url: serde::de::IgnoredAny,
    query: serde::de::IgnoredAny,
    retries: serde::de::IgnoredAny,
    #[serde(borrow)]
    request_headers: Vec<CountedHeader<'a>>,
    response_headers: serde::de::IgnoredAny,
    #[serde(borrow)]
    method: std::borrow::Cow<'a, str>,
    #[serde(default)]
    status: Option<u16>,
    latency_ms: f64,
    #[serde(default)]
    request_bytes: Option<u64>,
    #[serde(default)]
    response_bytes: Option<u64>,
    #[serde(default)]
    error_body: Option<String>,
    #[serde(default)]
    transport_error: Option<serde::de::IgnoredAny>,
}

/// A request header as the counts read it: by name, its value.
#[derive(Deserialize)]
struct CountedHeader<'a> {
    #[serde(borrow)]
    name: std::borrow::Cow<'a, str>,
    #[serde(borrow)]
    value: std::borrow::Cow<'a, str>,
}

/// A run's counts, taken a line at a time: the same figures as
/// [`summarize`] of its records.
#[derive(Default)]
pub struct Counter {
    requests: u64,
    errors: u64,
    misses: u64,
    bytes_up: u64,
    bytes_down: u64,
    first: Option<i64>,
    last: Option<i64>,
    starts: Vec<i64>,
    /// Lines given (the header is line 1), the last line when it did not
    /// read (torn, if nothing follows it), and the first that did not read
    /// with another after it.
    lines: u64,
    torn: Option<String>,
    unreadable: Option<String>,
    /// Requests by the client that sent them; the last user agent read and
    /// its client (an agent is the same request after request).
    clients: std::collections::HashMap<String, u64>,
    last_agent: Option<(String, Option<String>)>,
}

impl Counter {
    /// A line of a run file after its header: a record, the program's
    /// output, or a line that is neither (not counted: the last line torn,
    /// or, followed by another, a file that is not a run's).
    pub fn line(&mut self, line: &[u8]) {
        self.lines += 1;
        if self.unreadable.is_none() {
            self.unreadable = self.torn.take();
        } else {
            self.torn = None;
        }
        if line.starts_with(b"{\"log\"") {
            if let Some(u) = crate::run::unheard_in(line) {
                self.unheard(&u);
            }
            return;
        }
        if line.trim_ascii().is_empty() || crate::vitals::Line::is(line) {
            return;
        }
        let r = match serde_json::from_slice::<CountedLine>(line) {
            Ok(r) => r,
            Err(e) => {
                self.torn = Some(format!("line {}: {e}", self.lines + 1));
                return;
            }
        };
        // as [`Record::is_error`] says, a 2xx whose body said it failed too
        let error = r.status.is_none_or(|s| s >= 400)
            || r.transport_error.is_some()
            || (r.status.is_some_and(|s| (200..300).contains(&s)) && r.error_body.is_some());
        let miss = r.status == Some(404)
            && (r.method == "GET" || r.method == "HEAD")
            && !r
                .error_body
                .as_deref()
                .is_some_and(|b| b.contains("<Code>NoSuchBucket</Code>"));
        let agent = r
            .request_headers
            .iter()
            .find(|h| h.name.eq_ignore_ascii_case("user-agent"))
            .map(|h| h.value.as_ref());
        self.agent(agent);
        let latency_us = (r.latency_ms.clamp(0.0, reqlog::MAX_LATENCY_MS) * 1000.0) as i64;
        self.add(
            r.time.timestamp_micros(),
            latency_us,
            error,
            miss,
            r.request_bytes.unwrap_or(0),
            r.response_bytes.unwrap_or(0),
        );
    }

    pub fn record(&mut self, r: &Record) {
        let agent = r
            .request_headers()
            .iter()
            .find(|h| h.name.eq_ignore_ascii_case("user-agent"))
            .map(|h| h.value.as_str());
        self.agent(agent);
        self.add(
            r.time.timestamp_micros(),
            r.latency_us(),
            r.is_error(),
            is_miss(r),
            r.request_bytes.get().unwrap_or(0),
            r.response_bytes.get().unwrap_or(0),
        );
    }

    /// A request counted before failed after all, that much later.
    fn unheard(&mut self, u: &reqlog::Unheard) {
        if !u.failed {
            self.errors += 1;
            self.bytes_down = self.bytes_down.saturating_sub(u.bytes);
        }
        let end = u.ended_us + (u.ms * 1000.0) as i64;
        self.last = self.last.map(|l| l.max(end));
    }

    /// A request's user agent, counted by its client.
    fn agent(&mut self, agent: Option<&str>) {
        let Some(ua) = agent.map(str::trim).filter(|a| !a.is_empty()) else {
            return;
        };
        if self.last_agent.as_ref().is_none_or(|(a, _)| a != ua) {
            self.last_agent = Some((ua.to_string(), sonde_proxy::callers::client(ua)));
        }
        if let Some((_, Some(c))) = &self.last_agent {
            match self.clients.get_mut(c) {
                Some(n) => *n += 1,
                None => {
                    self.clients.insert(c.clone(), 1);
                }
            }
        }
    }

    /// The clients a run is named by: the one that sent most, and the next
    /// when each sent a tenth of the requests or more.
    fn clients(&self) -> Vec<String> {
        let mut by: Vec<(&String, &u64)> = self.clients.iter().collect();
        by.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
        let tenth = |n: u64| n * 10 >= self.requests;
        let mut out: Vec<String> = by.iter().take(1).map(|(c, _)| (*c).clone()).collect();
        if let [(_, first), (second, n), ..] = by[..]
            && tenth(*first)
            && tenth(*n)
        {
            out.push(second.clone());
        }
        out
    }

    fn add(&mut self, start: i64, latency_us: i64, error: bool, miss: bool, up: u64, down: u64) {
        self.requests += 1;
        self.misses += u64::from(miss);
        self.errors += u64::from(error && !miss);
        self.bytes_up += up;
        self.bytes_down += if error { 0 } else { down };
        let end = start + latency_us;
        self.first = Some(self.first.map_or(start, |f| f.min(start)));
        self.last = Some(self.last.map_or(end, |l| l.max(end)));
        self.starts.push(start);
    }

    /// The counts, of the file as it was when `stamp` was taken ([`stamp`],
    /// before it was read: a file written again while it was read is then
    /// counted again next time, not kept under the newer stamp).
    pub fn finish(self, stamp: Option<(u64, u64)>, header: &crate::run::RunHeader) -> Counted {
        let (len, modified_ns) = stamp.unwrap_or((0, 0));
        let mut shape = vec![0u32; SHAPE_BINS];
        if let (Some(a), Some(b)) = (self.starts.iter().min(), self.starts.iter().max()) {
            let span = (b - a).max(1) as f64;
            for t in &self.starts {
                let i = (((t - a) as f64 / span) * SHAPE_BINS as f64) as usize;
                shape[i.min(SHAPE_BINS - 1)] += 1;
            }
        }
        Counted {
            version: COUNTED_VERSION,
            len,
            modified_ns,
            created: header.created,
            endpoint: header.endpoint.clone(),
            command: header.command.clone(),
            name: header.name.clone(),
            program: crate::program::key_of(header),
            recording: header.is_recording(),
            incomplete: header.incomplete,
            git: header.git.clone(),
            requests: self.requests,
            errors: self.errors,
            misses: self.misses,
            seconds: match (self.first, self.last) {
                (Some(f), Some(l)) => (l - f) as f64 / 1e6,
                _ => 0.0,
            },
            program_ms: header.program_ms,
            bytes_up: self.bytes_up,
            bytes_down: self.bytes_down,
            clients: self.clients(),
            shape,
            unreadable: self.unreadable,
            figures: None,
        }
    }
}

/// A file's length and when it was last written, in ns (as finely as its
/// file system keeps it: a millisecond would not tell two writes apart that
/// one keeps to the nanosecond).
pub fn stamp(path: &std::path::Path) -> Option<(u64, u64)> {
    let m = std::fs::metadata(path).ok()?;
    let at = m
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX));
    Some((m.len(), at))
}

/// The counts kept of a run, when they are of the file as it is now:
/// in its folder's index.
pub fn kept(run: &std::path::Path) -> Option<Counted> {
    let c = crate::index::get(run).counted?;
    (c.version == COUNTED_VERSION && Some((c.len, c.modified_ns)) == stamp(run)).then_some(c)
}

/// Keeps a run's counts in its folder's index. A failure to write is no
/// error: they are counted again next time.
pub fn keep(run: &std::path::Path, c: &Counted) {
    crate::index::set(run, crate::index::Change::Counted(Box::new(c.clone())));
}

/// A run's counts: those kept beside it, or counted now in one pass over
/// its lines (no record is built) and, for a finished run, kept. `None`
/// when the file is not a run.
pub fn counted(run: &std::path::Path) -> Option<Counted> {
    if let Some(c) = kept(run) {
        return Some(c);
    }
    let at = stamp(run);
    let mut lines = crate::run::Lines::open(run).ok()?;
    let header: crate::run::RunHeader = serde_json::from_slice(lines.line().ok()??).ok()?;
    let mut n = Counter::default();
    // what reads is counted: a file cut short still lists
    while let Ok(Some(l)) = lines.line() {
        n.line(l);
    }
    let c = n.finish(at, &header);
    // a live recording is still growing: its counts would be stale at once
    if crate::run::is_compressed(run) {
        keep(run, &c);
    }
    Some(c)
}

/// A run's figures at `prices`: those kept beside it, or the run read
/// and analysed now and its figures kept. With them, its counts.
pub fn figures(
    run: &std::path::Path,
    prices: &crate::profile::RequestPrices,
) -> Option<(Counted, Figures)> {
    let path = run.to_string_lossy().into_owned();
    if let Some(c) = kept(run)
        && let Some(f) = c
            .figures
            .clone()
            .filter(|f| f.prices == *prices && f.analysis == ANALYSIS)
    {
        let mut f = f;
        // as it is named now: the folder may have moved
        f.point.path = path;
        return Some((c, f));
    }
    let at = stamp(run);
    let s = crate::run::RunFile::open_lean(run).ok()?;
    let f = figures_of(&path, &s, prices);
    let mut n = Counter::default();
    for r in &s.records {
        n.record(r);
    }
    let mut c = n.finish(at, &s.header);
    c.figures = Some(f.clone());
    if crate::run::is_compressed(run) {
        keep(run, &c);
    }
    Some((c, f))
}

/// The figures of a run already read.
pub fn figures_of(
    path: &str,
    s: &crate::run::RunFile,
    prices: &crate::profile::RequestPrices,
) -> Figures {
    let crate::view::Analysis {
        profile,
        observations: findings,
        why,
        time,
        ..
    } = crate::view::Analysis::of(s, prices);
    let own_ms = time.map(|t| t.own_ms);
    Figures {
        analysis: ANALYSIS.to_string(),
        prices: prices.clone(),
        point: crate::program::RunPoint {
            operations: crate::trend::operations(&why.kinds),
            again_requests: crate::why::again(&s.records).len(),
            own_ms,
            program_ms: s.header.program_ms,
            states: match s.header.program_ms {
                Some(_) => crate::trend::states(why.whole.as_ref()),
                None => Vec::new(),
            },
            retry_ms: why.retries.map(|r| r.lost_ms),
            ..crate::program::run_point(
                path,
                &s.header.created.to_rfc3339(),
                &s.records,
                &profile,
                &findings,
            )
        },
        warnings: findings
            .iter()
            .filter(|o| o.level == "warn")
            .map(crate::profile::finding_identity)
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqlog::Header;

    fn rec(op: &str, status: u16, ms: f64, at_ms: i64) -> Record {
        Record {
            kind: op.into(),
            status: Some(status),
            latency_ms: ms,
            time: chrono::DateTime::from_timestamp_millis(1_700_000_000_000 + at_ms).unwrap(),
            request_bytes: Some(10).into(),
            response_bytes: Some(100).into(),
            ..Default::default()
        }
    }

    #[test]
    fn a_missing_bucket_is_an_error_and_a_missing_key_a_lookup() {
        let mut key = rec("GetObject", 404, 1.0, 0);
        key.method = "GET".into();
        key.rare_mut().error_body = Some("<Error><Code>NoSuchKey</Code></Error>".into());
        let mut bucket = key.clone();
        bucket.rare_mut().error_body = Some("<Error><Code>NoSuchBucket</Code></Error>".into());
        assert!(is_miss(&key) && !is_failure(&key));
        assert!(!is_miss(&bucket) && is_failure(&bucket));
    }

    /// 34.6.0 said "time 27 ms" of a program that ran 538 ms (its requests'
    /// span), `runs` 538 ms and its trial 551 ms: the program's time is
    /// kept, said, and counted alike; the span is named where it is all.
    #[test]
    fn a_programs_time_is_its_own_start_to_exit() {
        let rs = [
            rec("GetObject", 200, 10.0, 0),
            rec("GetObject", 200, 10.0, 17),
        ];
        let mut header = crate::run::RunHeader::new("e", "", "", Some("python3 etl.py".into()));
        let profile = crate::profile::profile(&rs, &Default::default());
        let span = time_account(&rs, &summarize_run(&rs, &header), &profile, &header).unwrap();
        assert_eq!(span.phrases[0].key, "time.account.span");
        assert!(
            span.text.starts_with("first request to last 27"),
            "{}",
            span.text
        );
        header.program_start = Some(rs[0].time - chrono::Duration::milliseconds(500));
        header.program_ms = Some(538.0);
        let s = summarize_run(&rs, &header);
        assert_eq!(
            (s.program_ms, s.before_first_ms),
            (Some(538.0), Some(500.0))
        );
        assert_eq!(s.wall_ms(), 538.0);
        let t = time_account(&rs, &s, &profile, &header).unwrap();
        assert_eq!(t.phrases[0].key, "time.account");
        assert_eq!(t.wall_ms, 538.0);
        assert!(t.text.starts_with("your program ran 538"), "{}", t.text);
        assert!(
            t.text.contains("500 ms of it before its first request"),
            "{}",
            t.text
        );
        // a run file finished with it says it, and its counts take it
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("runs").join("p.sonde");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let w =
            crate::run::RunWriter::create(&path, &crate::run::RunHeader::new("e", "", "", None))
                .unwrap();
        for r in &rs {
            reqlog::Sink::write(&w, r);
        }
        w.flush().unwrap();
        drop(w);
        crate::run::finish(&path, Some((header.program_start.unwrap(), 538.0))).unwrap();
        let read = crate::run::RunFile::open(&path).unwrap();
        assert_eq!(read.header.program_ms, Some(538.0));
        assert_eq!(read.records.len(), 2);
        assert_eq!(counted(&path).unwrap().program_ms, Some(538.0));
    }

    /// 27.0's review: a time past a day (a clock's jump in an imported log)
    /// was the summary's as it was, and a day in the timeline's.
    #[test]
    fn a_requests_time_is_taken_as_the_timeline_takes_it() {
        let rs = [
            rec("GetObject", 200, 1e12, 0),
            rec("GetObject", 200, -5.0, 10),
        ];
        let s = summarize(&rs);
        let sig = crate::signals::signals(&rs, &Default::default());
        assert_eq!(s.operations[0].max_ms, reqlog::MAX_LATENCY_MS);
        assert_eq!(Some(s.operations[0].p99_ms), sig.latency.p99_ms);
        assert_eq!(s.operations[0].p50_ms, 0.0);
    }

    /// 52.0 said "waiting on the store 98 ms" and, in the table under it,
    /// "PutObject 1.20 s, p95 64 ms": the line left out what the requests
    /// waited for the program, the table did not. Every figure of one run,
    /// wherever it is shown, is of the store's time, and they agree.
    #[test]
    fn figures_of_one_run_agree_wherever_they_are_shown() {
        use crate::profile::{program_share, waits_ms};
        use crate::split::Dimension;
        let kinds = ["GetObject", "PutObject", "UploadPart"];
        // eight at a time, some a body the program was slow to send, some an
        // answer it was slow to take, some that failed or that sonde answered
        let rs: Vec<Record> = (0..400u32)
            .map(|i| {
                let (whole, n) = (20.0 + f64::from(i * 37 % 90), i64::from(i));
                let status = if i % 41 == 0 { 503 } else { 200 };
                let mut r = rec(kinds[i as usize % 3], status, whole, n / 8 * 70 + n % 8 * 3);
                r.id = u64::from(i) + 1;
                r.first_byte_ms = Some(whole * 0.7).into();
                r.bucket = Some("b".into());
                r.key = Some(format!("p{}/k{i}", i % 5).into());
                match i % 4 {
                    0 => r.waited.sending = (whole * 0.6) as f32,
                    1 => r.waited.taking = (whole * 0.2) as f32,
                    2 => r.waited.sending = (whole * 0.7) as f32,
                    _ => {}
                }
                r
            })
            .collect();
        let mut header = crate::run::RunHeader::new("e", "", "", Some("python3 etl.py".into()));
        header.program_start = Some(rs[0].time - chrono::Duration::milliseconds(100));
        header.program_ms = Some(9_000.0);
        let prices = Default::default();
        let near = |a: f64, b: f64, what: &str| {
            assert!((a - b).abs() < 0.01 + b.abs() * 1e-6, "{what}: {a}, {b}");
        };
        let a = crate::view::Analysis::of_records(&header, &rs, &prices);
        let (p, t) = (&a.profile, a.time.as_ref().unwrap());
        assert!(
            p.waiting_ms < p.in_flight_ms * 0.8,
            "{} {}",
            p.waiting_ms,
            p.in_flight_ms
        );
        // the line, the tables, the parts: one waiting
        near(t.waiting_ms, p.waiting_ms, "the line's and the profile's");
        near(
            t.own_ms + t.waiting_ms,
            t.wall_ms,
            "the program's and the store's",
        );
        near(
            p.groups.iter().map(|g| g.waited_ms).sum(),
            p.waiting_ms,
            "the kinds'",
        );
        near(p.groups.iter().map(|g| g.share).sum(), 1.0, "their shares");
        near(
            p.groups.iter().map(|g| g.program_ms).sum::<f64>() + p.waiting_ms,
            p.in_flight_ms,
            "what waited for the program, and for the store",
        );
        for by in [Dimension::Kind, Dimension::Prefix, Dimension::Size] {
            let s = crate::split::split(&rs, by, &prices);
            near(
                s.rows.iter().map(|r| r.waited_ms).sum(),
                p.waiting_ms,
                "a split's rows",
            );
            near(s.rows.iter().map(|r| r.share).sum(), 1.0, "their shares");
        }
        let parts = a.limit.as_ref().unwrap().parts;
        near(
            parts.first_byte_ms + parts.transfer_ms + parts.throttled_ms + parts.failed_ms,
            p.waiting_ms,
            "where the time went",
        );
        near(
            rs.iter()
                .zip(waits_ms(&rs))
                .map(|(r, w)| w * (1.0 - program_share(r)))
                .sum(),
            p.waiting_ms,
            "the requests' parts",
        );
        // one latency: the summary's, the table's, a split's, the signals'
        let s = summarize(&rs);
        let by_kind = crate::split::split(&rs, Dimension::Kind, &prices);
        for g in &p.groups {
            let o = s.operations.iter().find(|o| o.kind == g.kind).unwrap();
            let r = by_kind.rows.iter().find(|r| r.key == g.kind).unwrap();
            assert_eq!((o.p95_ms, o.max_ms), (g.p95_ms, g.max_ms));
            assert_eq!(r.p95_ms, Some(g.p95_ms));
            assert_eq!(r.waited_ms, g.waited_ms);
        }
        assert_eq!(a.signals.latency.p95_ms, Some(p.p95_ms));
        let slowest = p.samples.iter().map(|x| x.ms).fold(0.0, f64::max);
        near(
            slowest,
            p.groups.iter().map(|g| g.max_ms).fold(0.0, f64::max),
            "the slowest",
        );
        let tail = a.tail.as_ref().unwrap();
        assert!(tail.threshold_ms <= slowest + 0.05 && tail.median_ms <= tail.threshold_ms);
        near(
            tail.first_byte_ms + tail.transfer_ms + tail.failed_ms + tail.unsplit_ms,
            tail.ms,
            "the slowest requests' parts",
        );
        // and the run's point: what `runs`, `--since` and `max-waiting` go by
        let point = crate::program::run_point("", "", &rs, p, &a.observations);
        assert_eq!((point.waiting_ms, point.p95_ms), (p.waiting_ms, p.p95_ms));
        let mut live = crate::program::RunFigures::new(prices.clone());
        rs.iter().for_each(|r| live.add(r));
        assert_eq!(live.point().p95_ms, p.p95_ms);
        let off = live.point().waiting_ms / p.waiting_ms;
        assert!((0.8..1.25).contains(&off), "as it runs, about: {off}");
    }

    /// 33.0: the bytes' share of the waiting was weighed by each request's
    /// own time added up, so eight bodies moving at once for 720 ms were
    /// said to move for 1.28 s of a run whose every byte moved within 720 ms.
    #[test]
    fn bytes_moving_at_once_are_the_time_they_took_of_the_run() {
        // eight GETs at once, 800 ms each, their first byte after 80 ms;
        // then one request alone, 800 ms, all of it to its first byte
        let mut rs: Vec<Record> = (0..8)
            .map(|_| {
                let mut r = rec("GetObject", 200, 800.0, 0);
                r.first_byte_ms = Some(80.0).into();
                r
            })
            .collect();
        let mut alone = rec("GetObject", 200, 800.0, 800);
        alone.first_byte_ms = Some(800.0).into();
        rs.push(alone);
        let header = crate::run::RunHeader::new("e", "", "", Some("python3 etl.py".into()));
        let profile = crate::profile::profile(&rs, &Default::default());
        let t = time_account(&rs, &summarize(&rs), &profile, &header).expect("a program's run");
        assert_eq!((t.wall_ms, t.waiting_ms, t.own_ms), (1600.0, 1600.0, 0.0));
        // each of the eight waited 100 ms of the run, nine tenths of it moving
        assert!((t.transfer_ms - 720.0).abs() < 1e-6, "{}", t.transfer_ms);
        assert!(t.transfer_ms <= t.waiting_ms && t.own_ms + t.waiting_ms == t.wall_ms);
        // the run waited 880 ms for first bytes: not mostly its bytes moving
        assert_eq!(t.most, "requests");
    }

    #[test]
    fn counts() {
        let mut slow = rec("GetObject", 503, 80.0, 100);
        slow.rare_mut().error_body = Some("<Error><Code>SlowDown</Code></Error>".into());
        let mut refused = rec("DeleteObject", 403, 0.0, 150);
        refused.lists_mut().response_headers = vec![
            Header::new("x-sonde-proxy", "refused"),
            Header::new("x-sonde-policy", "no-delete"),
        ];
        refused.bucket = Some("b".into());
        refused.key = Some("old.csv".into());
        let s = summarize(&[
            rec("GetObject", 200, 10.0, 0),
            Record {
                method: "HEAD".into(),
                ..rec("HeadObject", 404, 1.0, 10)
            },
            rec("GetObject", 200, 30.0, 50),
            slow,
            rec("PutObject", 200, 20.0, 120),
            refused,
        ]);
        assert_eq!(s.requests, 6);
        assert_eq!(s.errors, 2);
        assert_eq!(s.misses, 1);
        assert_eq!(s.refused, 1);
        assert_eq!(s.bytes_up, 60);
        assert_eq!(s.bytes_down, 300);
        assert!(!s.error_codes.iter().any(|(c, _)| c.starts_with("404")));
        assert!((s.seconds - 0.18).abs() < 1e-9);
        assert_eq!(s.operations[0].kind, "GetObject");
        assert_eq!(s.operations[0].count, 3);
        assert_eq!(s.operations[0].p50_ms, 30.0);
        assert_eq!(s.operations[0].max_ms, 80.0);
        assert!(s.error_codes.contains(&("503 SlowDown".into(), 1)));
        assert!(s.error_codes.contains(&("refused by sonde".into(), 1)));
        // the refused request is named, with the policy that refused it
        assert_eq!(
            s.refusals,
            [Refusal {
                policy: "no-delete".into(),
                request: "DeleteObject b/old.csv".into()
            }]
        );
        assert_eq!(summarize(&[]), Summary::default());
    }

    #[test]
    fn an_operation_has_its_error_share_and_its_tail_and_says_when_it_is_of_few() {
        let mut rs: Vec<Record> = (0..100)
            .map(|i| {
                rec(
                    "GetObject",
                    if i < 5 { 500 } else { 200 },
                    f64::from(i + 1),
                    i64::from(i),
                )
            })
            .collect();
        rs.push(rec("PutObject", 200, 7.0, 500));
        let s = summarize(&rs);
        let get = &s.operations[0];
        assert_eq!((get.count, get.errors), (100, 5));
        assert_eq!(get.error_share, 0.05);
        assert_eq!(
            (get.p50_ms, get.p95_ms, get.p99_ms, get.max_ms),
            (50.0, 95.0, 99.0, 100.0)
        );
        assert!(!get.few);
        let put = &s.operations[1];
        assert!(put.few, "one request has no percentiles to speak of");
        let json = serde_json::to_value(&s).unwrap();
        assert_eq!(json["kinds"][0]["errorShare"], 0.05);
        assert_eq!(json["kinds"][0]["p99Ms"], 99.0);
        assert!(json["kinds"][0].get("few").is_none());
        assert_eq!(json["kinds"][1]["few"], true);
    }

    /// A fixture copied into a runs folder, compressed or not.
    fn fixture(dir: &std::path::Path, name: &str, compressed: bool) -> std::path::PathBuf {
        let from = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name);
        let to = dir.join(name);
        std::fs::copy(from, &to).unwrap();
        if compressed {
            crate::run::compress(&to).unwrap();
        }
        to
    }

    /// 47.0: an answer sonde had and the program did not get is read the same
    /// from the run's file whole, lean, as it grows, and by its lines; and it
    /// is what the run is limited by, not the store.
    #[test]
    fn an_answer_not_heard_is_said_after_its_request() {
        use reqlog::Sink;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hung.sonde");
        let from = crate::run::RunFile::open(&fixture(dir.path(), "etl-1-base.sonde", false));
        let from = from.unwrap();
        let mut records: Vec<_> = from.records.into_iter().take(6).collect();
        for r in &mut records {
            r.latency_ms = 5.0;
        }
        let start = records.iter().map(|r| r.time).min().unwrap();
        let mut header = crate::run::RunHeader::new("lake", "http://e", "r", None);
        header.program_start = Some(start);
        header.program_ms = Some(9_100.0);
        let w = crate::run::RunWriter::create(&path, &header).unwrap();
        for r in &records {
            w.write(r);
        }
        w.flush().unwrap();
        let mut grown = crate::run::RunFile::open(&path).unwrap();
        let at = std::fs::metadata(&path).unwrap().len();
        let last = records.last().unwrap();
        w.unheard(&reqlog::Unheard {
            ms: 9_000.0,
            ..reqlog::Unheard::of(last)
        });
        w.flush().unwrap();
        grown.read_more(&path, at).unwrap();
        let whole = crate::run::RunFile::open(&path).unwrap();
        let lean = crate::run::RunFile::read(&path, crate::run::Keep::Analysis).unwrap();
        for run in [&grown, &whole, &lean] {
            let r = run.records.iter().find(|r| r.id == last.id).unwrap();
            assert!((r.latency_ms - 9_005.0).abs() < 0.01, "{r:?}");
            assert_eq!(run.records.iter().filter(|r| r.is_error()).count(), 1);
            let a =
                crate::view::Analysis::of_records(&run.header, &run.records, &Default::default());
            let l = a.limit.unwrap();
            assert_eq!((l.kind, l.why), ("failed", Some("unheard")), "{}", l.text);
            assert!(l.text.contains("answered in 5.0 ms"), "{}", l.text);
        }
        assert_eq!(whole.logs.len(), 1);
        let (by_lines, all) = (
            counted(&path).unwrap(),
            summarize_run(&whole.records, &whole.header),
        );
        assert_eq!(
            (by_lines.requests, by_lines.errors, by_lines.bytes_down),
            (all.requests, all.errors, all.bytes_down)
        );
    }

    #[test]
    fn a_run_is_named_by_the_clients_that_sent_it() {
        let dir = tempfile::tempdir().unwrap();
        for (name, clients) in [
            ("etl-1-base.sonde", &["boto3"][..]),
            ("sdk-java.sonde", &["aws-sdk-java"]),
            ("delta.sonde", &["object_store"]),
            ("slatedb.sonde", &["object_store"]),
            // pyiceberg through pyarrow: its C++ SDK is what the requests say
            ("iceberg.sonde", &["aws-sdk-cpp"]),
            // pylance, and object_store for a quarter of them: both
            ("lance.sonde", &["Lance", "object_store"]),
        ] {
            let c = counted(&fixture(dir.path(), name, false)).unwrap();
            assert_eq!(c.clients, clients, "{name}");
            // and the same from the records
            let run = crate::run::RunFile::open(&dir.path().join(name)).unwrap();
            let mut n = Counter::default();
            for r in &run.records {
                n.record(r);
            }
            assert_eq!(n.finish(None, &run.header).clients, clients, "{name}");
        }
        // an application on top of an SDK is named, never a version
        let client = sonde_proxy::callers::client;
        let named = |ua| client(ua).unwrap();
        assert_eq!(
            named("pyiceberg/0.9.1 Boto3/1.44.1 Botocore/1.44.1"),
            "Iceberg (pyiceberg)"
        );
        assert_eq!(
            named("aws-cli/2.22.0 md/Botocore#2.0 ua/2.1 os/linux"),
            "aws-cli"
        );
        assert_eq!(named("object_store/0.14.2"), "object_store");
        assert_eq!(named("Boto3/1.44.1 md/Botocore#1.44.1"), "boto3");
        assert_eq!(
            named("duckdb/v1.1.3(linux_amd64) aws-sdk-cpp/1.11"),
            "DuckDB"
        );
        // no user agent: none
        let header = crate::run::RunHeader::new("e", "http://e", "r", None);
        let mut n = Counter::default();
        n.record(&Record {
            id: 1,
            method: "GET".into(),
            kind: "GetObject".into(),
            status: Some(200),
            ..Default::default()
        });
        assert!(n.finish(None, &header).clients.is_empty());
        // a client of a twentieth beside another: the one
        let mut n = Counter::default();
        for i in 0..20u64 {
            let mut r = Record {
                id: i + 1,
                method: "GET".into(),
                kind: "GetObject".into(),
                status: Some(200),
                ..Default::default()
            };
            r.lists_mut().request_headers = vec![Header {
                name: "User-Agent".into(),
                value: if i == 0 { "curl/8.5" } else { "rclone/v1.68" }.into(),
            }];
            n.record(&r);
        }
        assert_eq!(n.finish(None, &header).clients, ["rclone"]);
    }

    #[test]
    fn what_is_counted_a_line_at_a_time_is_what_the_records_sum_to() {
        let dir = tempfile::tempdir().unwrap();
        for name in [
            "slatedb.sonde",
            "sdk-python.sonde",
            "iceberg.sonde",
            "delta.sonde",
        ] {
            let path = fixture(dir.path(), name, true);
            let s = crate::run::RunFile::open(&path).unwrap();
            let sum = summarize(&s.records);
            let c = counted(&path).unwrap();
            assert_eq!(
                (c.requests, c.errors, c.misses, c.bytes_up, c.bytes_down),
                (
                    sum.requests,
                    sum.errors,
                    sum.misses,
                    sum.bytes_up,
                    sum.bytes_down
                ),
                "{name}"
            );
            // (to the microsecond: the one rounds each time, the other their difference)
            assert!((c.seconds - sum.seconds).abs() < 2e-6, "{name}");
            assert_eq!(c.shape.len(), SHAPE_BINS);
            assert_eq!(
                u64::from(c.shape.iter().sum::<u32>()),
                sum.requests,
                "{name}"
            );
            assert_eq!(c.created, s.header.created);
        }
    }

    #[test]
    fn counts_are_kept_in_the_index_of_a_finished_run_and_go_when_it_changes_or_is_forgotten() {
        let dir = tempfile::tempdir().unwrap();
        let index = |p: &std::path::Path| crate::index::get(p).counted;
        // a live (uncompressed) run is counted and nothing is kept
        let live = fixture(dir.path(), "slatedb.sonde", false);
        assert_eq!(counted(&live).unwrap().requests, 172);
        assert!(index(&live).is_none());
        // a finished one keeps its counts: the next listing reads only those
        crate::run::compress(&live).unwrap();
        let first = counted(&live).unwrap();
        assert!(index(&live).is_some());
        assert_eq!(kept(&live), Some(first.clone()));
        // another file in its place (another length): counted again
        let other = fixture(dir.path(), "delta.sonde", true);
        std::fs::copy(&other, &live).unwrap();
        assert_eq!(kept(&live), None);
        assert_eq!(counted(&live).unwrap().requests, 49);
        forget(&live);
        assert!(index(&live).is_none());
    }

    #[test]
    fn counts_are_of_the_file_as_it_was_before_it_was_read_to_the_nanosecond() {
        let dir = tempfile::tempdir().unwrap();
        let path = fixture(dir.path(), "slatedb.sonde", true);
        let c = counted(&path).unwrap();
        assert!(kept(&path).is_some());
        // written again within the same millisecond, the same length: counted again
        let f = std::fs::File::options().write(true).open(&path).unwrap();
        let t = std::time::UNIX_EPOCH + std::time::Duration::from_nanos(c.modified_ns + 1_000);
        f.set_modified(t).unwrap();
        drop(f);
        if stamp(&path).unwrap().1 != c.modified_ns {
            assert_eq!(kept(&path), None);
        }
        // the stamp a count is kept under is the one taken before it read:
        // a file written while it was read is not kept as counted
        let before = stamp(&path);
        let header = crate::run::read_header(&path).unwrap();
        let other = fixture(dir.path(), "delta.sonde", true);
        std::fs::copy(&other, &path).unwrap();
        keep(&path, &Counter::default().finish(before, &header));
        assert_eq!(kept(&path), None);
    }

    #[test]
    fn a_line_that_is_no_record_in_the_middle_is_said_and_a_torn_last_line_is_not() {
        let dir = tempfile::tempdir().unwrap();
        let path = fixture(dir.path(), "sdk-python.sonde", false);
        let whole = std::fs::read(&path).unwrap();
        let cut = |bytes: &[u8]| {
            std::fs::write(&path, bytes).unwrap();
            (
                counted(&path).unwrap(),
                crate::run::RunFile::open(&path).map(|s| s.records.len()),
            )
        };
        // the last line torn: both read the twelve before it
        let (c, read) = cut(&whole[..whole.len() - 30]);
        assert_eq!((c.requests, c.unreadable), (12, None));
        assert_eq!(read, Ok(12));
        // a line no record could be, with lines after it: both say so
        for junk in [&b"not json"[..], b"{\"id\": \"x\"}", b"{\"id\": 3}"] {
            let mut bad = whole.clone();
            let at = bad.iter().position(|b| *b == b'\n').unwrap() + 1;
            bad.splice(at..at, junk.iter().copied().chain(*b"\n"));
            let (c, read) = cut(&bad);
            let said = c.unreadable.expect("said");
            assert!(said.starts_with("line 2: "), "{said}");
            assert!(read.unwrap_err().starts_with("line 2: "));
        }
    }

    /// What the cache holds of a run, for the fixtures: when it changes,
    /// [`ANALYSIS`] must, or a run kept with the old figures keeps them.
    #[test]
    fn the_figures_kept_change_only_with_the_analysis_they_are_of() {
        let prices = crate::profile::RequestPrices::default();
        let mut all = String::new();
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        // the runs alone: a lock or a state file another test's reading leaves beside them is not one
        let mut names: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.extension().is_some_and(|x| x == "sonde"))
            .collect();
        names.sort();
        for path in names {
            let s = crate::run::RunFile::open(&path).unwrap();
            let mut f = figures_of("", &s, &prices);
            f.analysis.clear();
            all.push_str(&serde_json::to_string(&f).unwrap());
        }
        // FNV-1a: the same on every machine
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in all.as_bytes() {
            h = (h ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01b3);
        }
        // (what they hold is there to change: warnings among them)
        assert!(all.contains("\"warnings\":[\""), "{all}");
        const FIGURES: u64 = 0x6feb5773c43d977;
        assert_eq!(
            h, FIGURES,
            "the figures a run keeps changed: raise the number in `ANALYSIS` (summary.rs) and set FIGURES to {h:#x}"
        );
    }

    #[test]
    fn a_runs_figures_are_reckoned_once_and_again_at_other_prices() {
        let dir = tempfile::tempdir().unwrap();
        let path = fixture(dir.path(), "sdk-python.sonde", true);
        let prices = crate::profile::RequestPrices::default();
        let (c, f) = figures(&path, &prices).unwrap();
        assert_eq!((c.requests, f.point.requests), (13, 13));
        assert!(f.point.cost > 0.0);
        // kept: the same answer from the small file
        let again = kept(&path).unwrap();
        assert_eq!(again.figures.as_ref(), Some(&f));
        assert_eq!(f.analysis, ANALYSIS);
        assert_eq!(figures(&path, &prices).unwrap().1, f);
        // other prices are another cost
        let dear = crate::profile::RequestPrices {
            per_1000_writes: 50.0,
            ..prices
        };
        let (_, g) = figures(&path, &dear).unwrap();
        assert!(g.point.cost > f.point.cost * 100.0);
        assert_eq!(kept(&path).unwrap().figures.unwrap().prices, dear);
        // of another analysis: reckoned again
        let mut c = kept(&path).unwrap();
        c.figures.as_mut().unwrap().analysis = "15.0.0+1".into();
        c.figures.as_mut().unwrap().point.requests = 99;
        keep(&path, &c);
        assert_eq!(figures(&path, &dear).unwrap().1.point.requests, 13);
    }
}
