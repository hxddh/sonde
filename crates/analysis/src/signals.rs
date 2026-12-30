//! A run read by its four signals — rate, errors, latency, bytes — and how
//! many requests were in flight: each a figure with its line over the
//! run, on the slices the profile's charts use ([`Timeline`]). With them,
//! what the figures alone do not say: the time before an answer's first byte
//! against the rest, the sizes of bodies and how fast they moved, every
//! status the store gave and when, what each operation cost, and each
//! prefix's busiest second against S3's limit.
//!
//! One pass over the records and a few sorts: a million requests are read as
//! readily as a hundred.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap};

use std::sync::{Arc, OnceLock};

use parking_lot::Mutex;
use reqlog::Record;
use serde::Serialize;

use crate::profile::{
    Class, READS_PER_PREFIX, RequestPrices, Timeline, WRITES_PER_PREFIX, class, end_us,
    prefix_stats, price, start_us,
};
use crate::summary::is_failure;

/// Requests a second.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Rate {
    /// Over the whole run (none when the run took no time).
    pub value: Option<f64>,
    pub unit: &'static str,
    /// Slice by slice, in the same unit.
    pub series: Vec<f64>,
    pub requests: usize,
}

/// Failures of each kind: a lookup that found nothing is none of them.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ErrorCounts {
    /// 4xx, but a throttle.
    pub client: usize,
    /// 5xx, but a throttle; and a 2xx whose body said it failed (a
    /// completion's or a copy's `<Error>`): the store's.
    pub server: usize,
    /// The store asked the program to slow down (503 SlowDown, 429).
    pub throttled: usize,
    /// No answer, or one cut short.
    pub transport: usize,
    /// A fault scenario's doing, whatever it looked like: not the store's.
    pub injected: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Errors {
    /// The failed requests' share of all (0 to 1; none without a request).
    pub value: Option<f64>,
    pub unit: &'static str,
    /// Failed requests, slice by slice (the five kinds added up).
    pub series: Vec<f64>,
    pub count: usize,
    pub counts: ErrorCounts,
    /// Each kind, slice by slice.
    pub client: Vec<f64>,
    pub server: Vec<f64>,
    pub throttled: Vec<f64>,
    pub transport: Vec<f64>,
    pub injected: Vec<f64>,
    /// Times a request was sent again, slice by slice, and in all.
    pub retries: Vec<f64>,
    pub retries_total: u64,
    /// Requests the program gave up on: failures no retry followed
    /// ([`gave_up`]), what `max-errors` counts.
    pub gave_up: usize,
    /// The time the attempts that failed and were sent again took, in ms:
    /// what retrying cost the program. None when none was.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failed_ms: Option<f64>,
    /// Why requests had no answer, most often first ([`TRANSPORT_CAUSES`]
    /// at most): `connection refused`. Empty when every one had one.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub transport_causes: Vec<TransportCause>,
}

/// One reason requests had no answer, and how many.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TransportCause {
    pub cause: String,
    pub n: usize,
}

/// The most reasons [`Errors::transport_causes`] names.
pub const TRANSPORT_CAUSES: usize = 3;

/// Why a request had no answer, from its record's transport error: the
/// last of the error's chain, without the system's number
/// (`error sending request …: tcp connect error: Connection refused (os
/// error 111)` is `connection refused`). No URL is in it: one names the
/// request's key and query, a presigned one its signature.
pub fn transport_cause(error: &str) -> String {
    let last = error.rsplit(": ").next().unwrap_or(error).trim();
    let unnamed;
    let last = if last.contains("://") {
        unnamed = last
            .split_whitespace()
            .filter(|w| !w.contains("://"))
            .collect::<Vec<_>>()
            .join(" ");
        let t = unnamed.trim_end_matches(" for url").trim();
        if t.is_empty() { "no answer" } else { t }
    } else {
        last
    };
    let last = match last.rfind(" (os error ") {
        Some(i) if last.ends_with(')') => &last[..i],
        _ => last,
    };
    let mut c = last.chars();
    match c.next() {
        // `Connection refused`, not an acronym (`TLS`)
        Some(f) if c.clone().next().is_some_and(char::is_lowercase) => {
            f.to_lowercase().chain(c).collect()
        }
        _ => last.to_string(),
    }
}

/// LIST requests, and the keys they returned ([`reqlog::KEYS_HEADER`]).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Listing {
    pub lists: usize,
    pub keys: u64,
}

/// How long requests took. None of it is said of a log without times.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Latency {
    /// The median.
    pub value: Option<f64>,
    pub unit: &'static str,
    /// The median, slice by slice (0 in a slice without a request).
    pub series: Vec<f64>,
    pub p50_ms: Option<f64>,
    pub p95_ms: Option<f64>,
    pub p99_ms: Option<f64>,
    /// The bands over `series`.
    pub p95: Vec<f64>,
    pub p99: Vec<f64>,
}

/// Bytes of bodies a second, sent (up) and received (down).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Bytes {
    /// Both ways, over the whole run.
    pub value: Option<f64>,
    pub unit: &'static str,
    /// Both ways, slice by slice.
    pub series: Vec<f64>,
    pub up_per_sec: Option<f64>,
    pub down_per_sec: Option<f64>,
    pub up: Vec<f64>,
    pub down: Vec<f64>,
    pub up_bytes: u64,
    pub down_bytes: u64,
    /// Bytes read again: past each byte's first read of an object (ranges
    /// that overlap, an object read whole twice). None when none was.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub read_again: Option<u64>,
}

/// Requests in flight: saturation.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InFlight {
    /// The most at once (the profile's `peakInFlight`).
    pub value: Option<f64>,
    pub unit: &'static str,
    /// The most at once within each slice.
    pub series: Vec<f64>,
    pub peak: usize,
    pub peak_at_ms: f64,
    /// How many were in flight on average while any was (the profile's
    /// `meanInFlight`). None for a run whose times are not known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mean: Option<f64>,
}

/// One kind of request: the store's time to its answer's first byte, the
/// rest of the answer, and the program's own part.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FirstByteRow {
    pub kind: String,
    /// The requests whose first byte was timed.
    pub count: usize,
    /// Medians.
    pub first_byte_ms: f64,
    pub rest_ms: f64,
    /// Waiting for the program: its body to come, its answer to be taken
    /// (52.0; in neither of the others).
    pub program_ms: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FirstByte {
    /// Of the timed requests' time, the store's part before the first byte
    /// (0 to 1).
    pub share: f64,
    pub count: usize,
    /// Most requests first.
    pub kinds: Vec<FirstByteRow>,
}

/// Bodies of up to `le_bytes` (and more than the bucket before: each is
/// twice the last; 0 is the empty body).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SizeBucket {
    pub le_bytes: u64,
    pub count: usize,
    pub bytes: u64,
}

/// How fast one operation's bodies of one size moved.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Throughput {
    pub kind: String,
    /// The size bucket, by its upper bound in bytes.
    pub bucket: u64,
    pub count: usize,
    /// The median.
    pub mib_per_sec: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Sizes {
    /// Bodies sent and received, smallest first, from the first bucket with
    /// one to the last. A request whose size is not known is in neither.
    pub request: Vec<SizeBucket>,
    pub response: Vec<SizeBucket>,
    /// Time against size: transfers of [`TRANSFER_MIN`] and more, by
    /// operation and then size.
    pub throughput: Vec<Throughput>,
    /// All of them: the median (none without a timed transfer).
    pub mib_per_sec: Option<f64>,
}

/// One answer the run got, and when.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusRow {
    /// None: no answer.
    pub status: Option<u16>,
    /// S3's error code, where the answer's body gave one.
    pub code: Option<String>,
    pub count: usize,
    /// Of them, a fault scenario's.
    pub injected: usize,
    /// The first and the last, from the run's start.
    pub first_ms: f64,
    pub last_ms: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CostRow {
    pub kind: String,
    /// Its price class: "write", "list", "read" or "free".
    pub class: &'static str,
    pub requests: usize,
    /// Of them, the ones the store bills (it answered them, not 5xx).
    pub billed: usize,
    pub cost: f64,
    /// Of the run's cost (0 when it cost nothing).
    pub share: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CostBy {
    /// The profile's `cost.amount`.
    pub amount: f64,
    pub currency: String,
    /// Each kind of request, dearest first.
    #[serde(rename = "kinds")]
    pub operations: Vec<CostRow>,
}

/// A prefix's busiest second against what S3 serves a prefix.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrefixRate {
    pub prefix: String,
    /// The folders shown with it (the profile's).
    pub folders: usize,
    pub requests: usize,
    pub peak_reads: usize,
    pub peak_writes: usize,
    /// Of 11,000 reads and of 3,500 writes a second (1 is the limit).
    pub read_share: f64,
    pub write_share: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Signals {
    /// Where its first slice begins, from the run's start (the profile's
    /// `startMs`: 0 but for a stretch). The statuses' and the peak's times
    /// are from the run's start too.
    pub start_ms: f64,
    /// Whether the requests' times are known (the profile's rule).
    pub timed: bool,
    pub wall_ms: f64,
    /// The run took under a second ([`SHORT_MS`]): it has totals and no
    /// rates (`rate.value`, `bytes.value` and the two ways are none). Nine
    /// requests in a third of a second are not "27 a second".
    pub short: bool,
    /// The slices every series is over: the profile's `binMs` and `rate`.
    pub bin_ms: f64,
    pub bins: usize,
    pub rate: Rate,
    pub errors: Errors,
    pub latency: Latency,
    pub bytes: Bytes,
    pub in_flight: InFlight,
    /// None when no request's first byte was timed.
    pub first_byte: Option<FirstByte>,
    pub sizes: Sizes,
    /// Most frequent first.
    pub statuses: Vec<StatusRow>,
    pub cost: CostBy,
    /// The profile's prefixes, in its order.
    pub prefixes: Vec<PrefixRate>,
    /// Connections the program opened to sonde: the requests that were the
    /// first their connection carried ([`reqlog::CONN_HEADER`]). None for a
    /// run recorded before 34.6.0, or an imported log: none was marked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub connections: Option<usize>,
    /// None for a run that listed nothing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub listing: Option<Listing>,
}

/// The store not reached: every request had no answer, or the first had
/// none (no answer of the store's: a trial's fault is sonde's). One line,
/// with why and where: `sonde could not reach URL: connection refused`.
/// Not the program's own body cut short (it hung up mid-upload), nor an
/// answer whose body was cut: the store was reached (39.0: both said it
/// was not).
pub fn unreachable(records: &[Record], url: &str) -> Option<String> {
    unreachable_phrase(records, url).map(|p| unreachable_said(&p, ""))
}

/// [`unreachable_phrase`] as the CLI says it: with its next step, the
/// endpoint named where the run was of one configured (40.0: it was not).
pub fn unreachable_said(p: &crate::phrase::Phrase, endpoint: &str) -> String {
    let test = match endpoint {
        "" | "adhoc" | "demo" => "sonde endpoints test".to_string(),
        e => format!("sonde endpoints test {e}"),
    };
    format!("{}; `{test}` says what is wrong", p.en())
}

/// [`unreachable`]'s sentence, as a phrase: the app's run says it as its
/// head (39.0: "Limited by your program's own work"), the CLI with its next
/// step.
pub fn unreachable_phrase(records: &[Record], url: &str) -> Option<crate::phrase::Phrase> {
    fn lost(r: &Record) -> Option<&str> {
        let answered = r.status.is_some() || r.first_byte_ms.get().is_some();
        r.rare()
            .injected
            .is_none()
            .then(|| r.rare().transport_error.as_deref())
            .flatten()
            .filter(|e| !answered && !e.starts_with(PROGRAMS_BODY))
    }
    // (every one lost has its first lost too)
    let first = records.iter().min_by_key(|r| (r.time, r.id))?;
    let error = lost(first)?;
    let every = records.iter().all(|r| lost(r).is_some());
    Some(crate::phrase::p(
        if every {
            "unreachable"
        } else {
            "unreachable.first"
        },
        &[("url", url.to_string()), ("why", transport_cause(error))],
    ))
}

/// How sonde's proxy begins the error of a request whose own body failed
/// (cut short, not the length it said): the program's doing, not the
/// store's.
const PROGRAMS_BODY: &str = "sonde could not read the request body";

/// The request whose answer the program waited longest for after sonde had
/// it ([`reqlog::Unheard`]), and how long, in ms.
pub fn unheard(records: &[Record]) -> Option<(&Record, f64)> {
    let of = |r: &Record| {
        let mut said = r.response_headers().iter();
        let h = said.find(|h| h.name == reqlog::UNHEARD_HEADER)?;
        h.value.parse::<f64>().ok()
    };
    (records.iter())
        .filter(|r| r.rare().transport_error.is_some())
        .filter_map(|r| Some((r, of(r)?)))
        .max_by(|a, b| a.1.total_cmp(&b.1))
}

/// [`Signals::listing`] of `records`.
pub fn listing(records: &[Record]) -> Option<Listing> {
    let mut out = Listing { lists: 0, keys: 0 };
    for r in records.iter().filter(|r| reqlog::is_listing(&r.kind)) {
        out.lists += 1;
        out.keys += r
            .response_headers()
            .iter()
            .find(|h| h.name.eq_ignore_ascii_case(reqlog::KEYS_HEADER))
            .and_then(|h| h.value.trim().parse::<u64>().ok())
            .unwrap_or(0);
    }
    (out.lists > 0).then_some(out)
}

/// The causes of `records`' answers that never came ([`transport_cause`]),
/// most often first: a trial's own faults are not the store's.
pub fn transport_causes(records: &[Record]) -> Vec<TransportCause> {
    let mut by: BTreeMap<String, usize> = BTreeMap::new();
    for r in records.iter().filter(|r| r.rare().injected.is_none()) {
        if let Some(e) = r.rare().transport_error.as_deref() {
            *by.entry(transport_cause(e)).or_default() += 1;
        }
    }
    let mut out: Vec<TransportCause> = by
        .into_iter()
        .map(|(cause, n)| TransportCause { cause, n })
        .collect();
    out.sort_by(|a, b| b.n.cmp(&a.n).then(a.cause.cmp(&b.cause)));
    out.truncate(TRANSPORT_CAUSES);
    out
}

/// [`Signals::connections`]: how many of `records` opened a connection,
/// none when none is marked (a run that said nothing of its connections).
pub fn connections(records: &[Record]) -> Option<usize> {
    Some(records.iter().filter(|r| r.opened_connection()).count()).filter(|&n| n > 0)
}

/// A run under this long has no rate: there was no second to have one in.
pub const SHORT_MS: f64 = 1000.0;

/// Under this many requests a run has no shape over its time to draw: a
/// sparkline of it is a few stray ticks (the app's `FEW`).
pub const FEW: usize = 20;

/// How long after a failure its retry may start: the bound the episodes
/// group a request's attempts by.
pub const RETRY_WINDOW_US: i64 = 60_000_000;

/// Under this a steady wait is an SDK's fixed backoff, not a program's poll.
const POLL_MIN_US: i64 = 200_000;

/// How long the store took over a request, as every table, chart and percentile
/// takes it: its time ([`whole_ms`]) less what of it waited for the program
/// ([`crate::profile::program_share`]; 53.0: a body the program was slow to
/// send was the store's latency).
pub fn took_ms(r: &Record) -> f64 {
    whole_ms(r) * (1.0 - crate::profile::program_share(r))
}

/// A request's own time, start to end: never negative, never
/// past a day ([`reqlog::MAX_LATENCY_MS`]), as its span on the timeline is.
pub(crate) fn whole_ms(r: &Record) -> f64 {
    if r.latency_ms.is_finite() {
        r.latency_ms.clamp(0.0, reqlog::MAX_LATENCY_MS)
    } else {
        0.0
    }
}

/// A request's name, as its retry repeats it: [`sonde_proxy::fault::identity_of`]
/// and its `Range` (two ranges of one object are two requests).
pub(crate) fn request_name(r: &Record) -> String {
    let range = r
        .request_headers()
        .iter()
        .find(|h| h.name.eq_ignore_ascii_case("range"))
        .map_or("", |h| h.value.trim());
    format!("{} {range}", sonde_proxy::fault::identity_of(r))
}

/// Which records are requests the program gave up on: a failure (not a
/// miss) that no retry followed ([`retry_links`] has the rule). A request
/// retried until it succeeded is none; one that failed after its retries,
/// or was never sent again, is one, counted once, by its last attempt.
pub fn gave_up(records: &[Record]) -> Vec<bool> {
    let mut failed: Vec<bool> = records.iter().map(is_failure).collect();
    for &(failure, _) in retry_links(records).iter() {
        failed[failure] = false;
    }
    failed
}

/// How many times a request was sent again after a failure ([`retry_links`]).
pub fn retries(records: &[Record]) -> u64 {
    retry_links(records).len() as u64
}

/// Each retry, as (the failure, the record that sent it again), by index:
/// the same request sent again after a failure that asks for it.
///
/// The rule. A request is named by [`sonde_proxy::fault::identity_of`] and its
/// `Range` (two ranges of one object are two requests). After a retryable
/// failure ([`crate::episode::retryable`]: no answer, a 408, 429, 500, 502,
/// 503 or 504, SlowDown), its retry is the next request of that name, in
/// the order of their times and not of the file, that starts once the
/// failure was answered and within [`RETRY_WINDOW_US`] of it. A request is
/// the retry of one failure at most. And a request that fails three times
/// or more in a row at a steady pace of [`POLL_MIN_US`] or more (waits
/// within a tenth of their median) is a program polling a key that keeps
/// failing, not an SDK backing off: none of those is a retry. (An SDK set
/// to wait a fixed fifth of a second or more between three attempts reads
/// as that poll; the SDKs' own backoff grows or is jittered.)
///
/// Worked out once a run while it is [`held`].
pub(crate) fn retry_links(records: &[Record]) -> Arc<Vec<(usize, usize)>> {
    let of = at(records);
    let held = (HELD.lock().iter())
        .find(|(a, _)| *a == of)
        .map(|(_, links)| links.clone());
    match held {
        Some(links) => links.get_or_init(|| Arc::new(links_of(records))).clone(),
        None => Arc::new(links_of(records)),
    }
}

type Links = Arc<OnceLock<Arc<Vec<(usize, usize)>>>>;

/// The runs being analysed, by where their records are.
static HELD: Mutex<Vec<((usize, usize), Links)>> = Mutex::new(Vec::new());

fn at(records: &[Record]) -> (usize, usize) {
    (records.as_ptr() as usize, records.len())
}

/// Holds what is worked out of a run once ([`retry_links`], asked for by ten
/// of an analysis's steps) while its records are borrowed: nothing moves or
/// changes them meanwhile.
pub(crate) struct Held<'a>(&'a [Record], Links);

pub(crate) fn held(records: &[Record]) -> Held<'_> {
    let links = Links::default();
    HELD.lock().push((at(records), links.clone()));
    Held(records, links)
}

impl Drop for Held<'_> {
    fn drop(&mut self) {
        let of = at(self.0);
        HELD.lock()
            .retain(|(a, l)| *a != of || !Arc::ptr_eq(l, &self.1));
    }
}

fn links_of(records: &[Record]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    // only the places a failure was at are named: naming every request of a
    // large run would cost more than the rest of this pass
    let places: std::collections::HashSet<(Option<&str>, Option<&str>)> = records
        .iter()
        .filter(|r| crate::episode::retryable(r))
        .map(|r| (r.bucket.as_deref(), r.key.as_deref()))
        .collect();
    if places.is_empty() {
        return out;
    }
    // the requests there by their name: by a hash of it, sorted (no name is
    // kept), and by the name itself where two hashes meet
    let hash = |r: &Record| {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        request_name(r).hash(&mut h);
        h.finish()
    };
    let mut named: Vec<(u64, u32)> = records
        .iter()
        .enumerate()
        .filter(|(_, r)| places.contains(&(r.bucket.as_deref(), r.key.as_deref())))
        .map(|(i, r)| (hash(r), i as u32))
        .collect();
    named.sort_unstable();
    for same in named.chunk_by(|a, b| a.0 == b.0) {
        let mut group: Vec<usize> = same.iter().map(|&(_, i)| i as usize).collect();
        if group.len() > 1 {
            let mut by_name: Vec<(String, usize)> = group
                .iter()
                .map(|&i| (request_name(&records[i]), i))
                .collect();
            by_name.sort_unstable();
            for one in by_name.chunk_by(|a, b| a.0 == b.0) {
                group = one.iter().map(|(_, i)| *i).collect();
                link_retries(records, &mut group, &mut out);
            }
        } else {
            link_retries(records, &mut group, &mut out);
        }
    }
    out
}

/// The call a request was an attempt of, as the SDK said it (its
/// `amz-sdk-invocation-id`, the same for each attempt of one call), and
/// which attempt (`amz-sdk-request: attempt=2; max=3`).
pub(crate) fn attempt_of(r: &Record) -> Option<(&str, u32)> {
    let header = |n: &str| {
        r.request_headers()
            .iter()
            .find(|h| h.name.eq_ignore_ascii_case(n))
            .map(|h| h.value.trim())
    };
    let call = header("amz-sdk-invocation-id").filter(|v| !v.is_empty())?;
    let n = header("amz-sdk-request")?
        .split(';')
        .find_map(|p| p.trim().strip_prefix("attempt="))?
        .trim()
        .parse()
        .ok()?;
    Some((call, n))
}

/// An attempt the SDK numbered whose call id a lean read took out (or
/// left empty): the only attempt of its call ([`crate::run::Keep::Analysis`]).
fn numbered_alone(r: &Record) -> bool {
    let mut id = true;
    let mut n = false;
    for h in r.request_headers() {
        if h.name.eq_ignore_ascii_case("amz-sdk-invocation-id") {
            id = h.value.trim().is_empty();
        } else if h.name.eq_ignore_ascii_case("amz-sdk-request") {
            n = h.value.contains("attempt=");
        }
    }
    id && n
}

/// [`retry_links`] among the requests of one name (`group`, by index).
/// Attempts the SDK numbered ([`attempt_of`]) are linked by that: a retry
/// is the next attempt of the same call under a number no lower (one sent
/// again under the same number too), each the retry of one failure at most, and
/// two calls are never one's retry (a program polling with its SDK is not
/// read as backing off). Requests no SDK numbered are linked by their times.
fn link_retries(records: &[Record], group: &mut [usize], out: &mut Vec<(usize, usize)>) {
    if !group
        .iter()
        .any(|&i| crate::episode::retryable(&records[i]))
    {
        return;
    }
    // the SDK's own numbering first: a failure's retry is the next attempt
    // of its call, under a number no lower (an SDK that sends again under the
    // same number, that one), each attempt the retry of one failure at most;
    // two calls are never one's retry. Bucketed by call, so a key failed on
    // by thousands of calls is read once.
    let mut calls: std::collections::HashMap<&str, Vec<(usize, u32)>> =
        std::collections::HashMap::new();
    for &i in group.iter() {
        if let Some((call, n)) = attempt_of(&records[i]) {
            calls.entry(call).or_default().push((i, n));
        }
    }
    for attempts in calls.values_mut() {
        attempts.sort_by_key(|&(i, _)| (start_us(&records[i]), records[i].id));
        let mut taken = vec![false; attempts.len()];
        for at in 0..attempts.len() {
            let (failure, n) = attempts[at];
            if !crate::episode::retryable(&records[failure]) {
                continue;
            }
            let told = end_us(&records[failure]);
            let next = (at + 1..attempts.len()).find(|&k| {
                !taken[k] && attempts[k].1 >= n && start_us(&records[attempts[k].0]) >= told
            });
            if let Some(k) = next {
                out.push((failure, attempts[k].0));
                taken[k] = true;
            }
        }
    }
    // requests no SDK numbered are read by their times (a lean read's call
    // of one attempt, its id left empty, was numbered: linked to nothing)
    let mut rest: Vec<usize> = group
        .iter()
        .copied()
        .filter(|&i| attempt_of(&records[i]).is_none() && !numbered_alone(&records[i]))
        .collect();
    link_by_time(records, &mut rest, out)
}

/// [`link_retries`] by the requests' times, for attempts no SDK numbered.
fn link_by_time(records: &[Record], group: &mut [usize], out: &mut Vec<(usize, usize)>) {
    if !group
        .iter()
        .any(|&i| crate::episode::retryable(&records[i]))
    {
        return;
    }
    group.sort_by_key(|&i| (start_us(&records[i]), records[i].id));
    // (failure, its retry, the wait between them), in time order
    let mut links: Vec<(usize, usize, i64)> = Vec::new();
    let mut free = 0;
    for at in 0..group.len() {
        let r = &records[group[at]];
        if !crate::episode::retryable(r) {
            continue;
        }
        let told = end_us(r);
        free = free.max(at + 1);
        while free < group.len() && start_us(&records[group[free]]) < told {
            free += 1;
        }
        if let Some(&next) = group.get(free) {
            let wait = start_us(&records[next]) - told;
            if wait <= RETRY_WINDOW_US {
                links.push((at, free, wait));
                free += 1;
            }
        }
    }
    // chains of failures each followed by the next: a steady one is a poll
    let mut i = 0;
    while i < links.len() {
        let mut j = i + 1;
        while j < links.len() && links[j].0 == links[j - 1].1 {
            j += 1;
        }
        let chain = &links[i..j];
        let mut waits: Vec<i64> = chain.iter().map(|l| l.2).collect();
        waits.sort_unstable();
        let mid = waits[waits.len() / 2];
        let poll = chain.len() >= 3
            && waits[0] >= POLL_MIN_US
            && (waits[waits.len() - 1] - waits[0]) * 10 <= mid;
        if !poll {
            out.extend(chain.iter().map(|l| (group[l.0], group[l.1])));
        }
        i = j;
    }
}

/// The smallest body whose transfer is timed against its size: under it the
/// time is the request's, not the bytes'.
pub const TRANSFER_MIN: u64 = 64 * 1024;

const MIB: f64 = 1024.0 * 1024.0;

/// S3's code in an error body: the XML's `<Code>`, or the word before the
/// colon of "Code: message".
pub(crate) fn s3_code(body: &str) -> Option<&str> {
    if let Some(i) = body.find("<Code>") {
        let rest = &body[i + 6..];
        return rest.find("</Code>").map(|e| &rest[..e]);
    }
    let code = body.split_once(':')?.0.trim();
    (!code.is_empty()
        && code.len() <= 64
        && code
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_'))
    .then_some(code)
}

/// A size's bucket: 0 for the empty body, then one per power of two.
fn size_bucket(n: u64) -> usize {
    if n == 0 {
        0
    } else {
        1 + (64 - (n - 1).leading_zeros() as usize)
    }
}

fn bucket_le(i: usize) -> u64 {
    if i == 0 { 0 } else { 1u64 << (i - 1).min(63) }
}

struct SizeHist {
    count: [usize; 66],
    bytes: [u64; 66],
}

impl SizeHist {
    fn new() -> Self {
        SizeHist {
            count: [0; 66],
            bytes: [0; 66],
        }
    }

    fn add(&mut self, n: u64) {
        let i = size_bucket(n);
        self.count[i] += 1;
        self.bytes[i] += n;
    }

    fn buckets(&self) -> Vec<SizeBucket> {
        let Some(first) = self.count.iter().position(|n| *n > 0) else {
            return Vec::new();
        };
        let last = self.count.iter().rposition(|n| *n > 0).unwrap_or(first);
        (first..=last)
            // the empty body is its own bar, not the low end of a run of empty ones
            .filter(|i| *i == first || self.count[*i] > 0 || *i > self.first_sized())
            .map(|i| SizeBucket {
                le_bytes: bucket_le(i),
                count: self.count[i],
                bytes: self.bytes[i],
            })
            .collect()
    }

    /// The first bucket with a body that has bytes.
    fn first_sized(&self) -> usize {
        self.count
            .iter()
            .skip(1)
            .position(|n| *n > 0)
            .map_or(usize::MAX, |i| i + 1)
    }
}

/// What a kind of request adds up to.
struct Op {
    class: &'static str,
    requests: usize,
    billed: usize,
    cost: f64,
    first_byte: Vec<f64>,
    rest: Vec<f64>,
    program: Vec<f64>,
}

fn class_name(r: &Record) -> &'static str {
    match class(r) {
        Class::Free => "free",
        Class::Write if r.kind.starts_with("List") => "list",
        Class::Write => "write",
        Class::Read => "read",
    }
}

/// [`percentile`] of values in any order: the same figure, without sorting
/// them all (they are left partly ordered).
fn quantile(v: &mut [f64], q: f64) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    let i = ((v.len() as f64 * q).ceil() as usize).clamp(1, v.len()) - 1;
    *v.select_nth_unstable_by(i, f64::total_cmp).1
}

/// The median, p95 and p99 of values in any order: the highest first, and
/// each of the others among what is left under it.
fn bands(v: &mut [f64]) -> (f64, f64, f64) {
    if v.is_empty() {
        return (0.0, 0.0, 0.0);
    }
    let at = |q: f64| ((v.len() as f64 * q).ceil() as usize).clamp(1, v.len()) - 1;
    let (i50, i95, i99) = (at(0.5), at(0.95), at(0.99));
    let p99 = *v.select_nth_unstable_by(i99, f64::total_cmp).1;
    let v = &mut v[..=i99];
    let p95 = *v.select_nth_unstable_by(i95, f64::total_cmp).1;
    let v = &mut v[..=i95];
    (*v.select_nth_unstable_by(i50, f64::total_cmp).1, p95, p99)
}

fn median(v: &mut [f64]) -> f64 {
    quantile(v, 0.5)
}

/// [`signals`] of a run as its header has it: one whose times are to the
/// second (an imported log's) says no figure of how many were in flight at
/// once, where the page and the app would read "up to N at once".
pub fn of_run(
    records: &[Record],
    prices: &RequestPrices,
    header: &crate::run::RunHeader,
) -> Signals {
    let mut s = signals(records, prices);
    if header.whole_seconds {
        s.in_flight.value = None;
        s.in_flight.mean = None;
    }
    s
}

pub fn signals(records: &[Record], prices: &RequestPrices) -> Signals {
    signals_from(records, prices, None)
}

/// [`signals`] of a stretch of a run whose first request started at
/// `origin_us`: on the run's axis, as [`crate::profile::profile_from`].
pub fn signals_from(records: &[Record], prices: &RequestPrices, origin_us: Option<i64>) -> Signals {
    let tl = Timeline::from_origin(records, origin_us);
    let start_ms = tl.map_or(0.0, |t| t.start_ms);
    let bins = tl.map_or(0, |t| t.bins);
    let bin_ms = tl.map_or(1.0, |t| t.bin_ms);
    let bin_s = bin_ms / 1000.0;
    let t0 = tl.map_or(0, |t| t.t0_us);
    let wall_ms = tl.map_or(0.0, |t| t.wall_us as f64 / 1000.0);
    // a log without times (CloudTrail) says what was asked and when, not how long it took
    let timed = records.iter().any(|r| r.latency_ms > 0.0);

    let zeros = || vec![0f64; bins];
    let (mut n, mut up, mut down) = (zeros(), zeros(), zeros());
    let (mut client, mut server, mut throttled, mut transport, mut injected) =
        (zeros(), zeros(), zeros(), zeros(), zeros());
    let mut retries = zeros();
    // each slice's times side by side in one list, made at its size: the
    // slices' requests counted first
    let mut slice_at = vec![0usize; bins + 1];
    if let Some(tl) = &tl {
        for r in records {
            slice_at[tl.bin_of(r) + 1] += 1;
        }
    }
    for i in 0..bins {
        slice_at[i + 1] += slice_at[i];
    }
    let mut took = vec![0f64; slice_at[bins]];
    let mut filled = slice_at.clone();
    let mut counts = ErrorCounts::default();
    let (mut up_bytes, mut down_bytes, mut retries_total) = (0u64, 0u64, 0u64);
    let mut ops: BTreeMap<&str, Op> = BTreeMap::new();
    let (mut sent, mut received) = (SizeHist::new(), SizeHist::new());
    let mut statuses: BTreeMap<(Option<u16>, Option<&str>), StatusRow> = BTreeMap::new();
    let mut amount = 0f64;
    let mut spans: Vec<(i64, i64)> = Vec::new();
    // each retry once: which records were sent again, and which failures were followed by none
    let links = retry_links(records);
    let mut sent_again = vec![false; records.len()];
    let mut followed = vec![false; records.len()];
    for &(failure, retry) in links.iter() {
        sent_again[retry] = true;
        followed[failure] = true;
    }
    let given_up = records
        .iter()
        .zip(&followed)
        .filter(|(r, f)| !**f && is_failure(r))
        .count();
    let failed_ms: f64 = records
        .iter()
        .zip(&followed)
        .filter(|(_, f)| **f)
        .map(|(r, _)| whole_ms(r))
        .sum();

    for (at, r) in records.iter().enumerate() {
        let Some(tl) = &tl else { break };
        let i = tl.bin_of(r);
        let s = start_us(r);
        let at_store_ms = took_ms(r);
        n[i] += 1.0;
        took[filled[i]] = at_store_ms;
        filled[i] += 1;

        let (u, d) = (
            r.request_bytes.get().unwrap_or(0),
            r.response_bytes.get().unwrap_or(0),
        );
        up[i] += u as f64;
        down[i] += d as f64;
        up_bytes += u;
        down_bytes += d;
        if let Some(b) = r.request_bytes.get() {
            sent.add(b);
        }
        if let Some(b) = r.response_bytes.get() {
            received.add(b);
        }

        // a retry is counted where it is known: inside a record (sonde's own
        // client says how many it took), or as a record of its own, which is
        // how a program's SDK retries through the proxy: the same request
        // again after an answer that asks for it ([`retry_links`] has the rule)
        let again = u32::from(sent_again[at]);
        let mine = u32::from(r.retries);
        retries[i] += (mine + again) as f64;
        retries_total += (mine + again) as u64;
        if is_failure(r) {
            // what sonde did in the store's place is not the store's failure
            let (series, count) = if r.rare().injected.is_some() {
                (&mut injected, &mut counts.injected)
            } else if r.status.is_none() || r.rare().transport_error.is_some() {
                (&mut transport, &mut counts.transport)
            } else if crate::profile::throttled(r) {
                (&mut throttled, &mut counts.throttled)
            } else if r.status.is_some_and(|s| s >= 500) || r.is_error_in_2xx() {
                (&mut server, &mut counts.server)
            } else {
                (&mut client, &mut counts.client)
            };
            series[i] += 1.0;
            *count += 1;
        }

        let cost = price(r, prices);
        // in the records' order, as the profile adds it up: the same figure
        amount += cost;
        let op = ops.entry(r.kind.as_str()).or_insert_with(|| Op {
            class: class_name(r),
            requests: 0,
            billed: 0,
            cost: 0.0,
            first_byte: Vec::new(),
            rest: Vec::new(),
            program: Vec::new(),
        });
        op.requests += 1;
        op.billed += usize::from(crate::profile::billed(r));
        op.cost += cost;
        let at = (s - t0) as f64 / 1000.0 + start_ms;
        let code = r.rare().error_body.as_deref().and_then(s3_code);
        let row = statuses
            .entry((r.status, code))
            .or_insert_with(|| StatusRow {
                status: r.status,
                code: code.map(str::to_string),
                count: 0,
                injected: 0,
                first_ms: at,
                last_ms: at,
            });
        row.count += 1;
        row.injected += usize::from(r.rare().injected.is_some());
        row.first_ms = row.first_ms.min(at);
        row.last_ms = row.last_ms.max(at);

        // a request that took no time is never in flight (the profile's rule)
        let e = end_us(r);
        if e > s {
            spans.push((s, e));
        }
    }

    // latency: the whole run's and each slice's, by the profile's definition
    let (mut p50, mut p95, mut p99) = (zeros(), zeros(), zeros());
    for i in 0..bins {
        let l = &mut took[slice_at[i]..slice_at[i + 1]];
        if !l.is_empty() {
            (p50[i], p95[i], p99[i]) = bands(l);
        }
    }
    // (the slices' times are every request's: the whole run's, once the slices are done)
    let whole = bands(&mut took);
    drop(took);
    let (whole50, whole95, whole99) = (
        timed.then_some(whole.0),
        timed.then_some(whole.1),
        timed.then_some(whole.2),
    );

    // in flight: the requests in the order they started, the ends of those
    // still running kept by time (as many as are in flight, never all of
    // them); an end before a start at one instant. Each slice keeps the most
    // it saw, what ran into it included
    if !spans.is_sorted() {
        spans.sort_unstable();
    }
    // on average while any was: their time over the time any ran
    let (mut summed, mut busy, mut reach_end) = (0i64, 0i64, i64::MIN);
    for &(s, e) in &spans {
        summed += e - s;
        busy += (e - s.max(reach_end)).max(0);
        reach_end = reach_end.max(e);
    }
    let mean = (timed && busy > 0).then_some(summed as f64 / busy as f64);
    let mut in_flight = zeros();
    let (mut level, mut peak, mut peak_at) = (0usize, 0usize, 0f64);
    // a slice is a whole number of ms: its edges are counted, not divided for
    let bin_us = (bin_ms * 1000.0).round() as i64;
    let mut cur = 0usize;
    let mut running: BinaryHeap<Reverse<i64>> = BinaryHeap::new();
    let mut reach = |t: i64, level: usize, in_flight: &mut Vec<f64>| {
        while cur + 1 < bins && t >= t0 + (cur as i64 + 1) * bin_us {
            cur += 1;
            in_flight[cur] = level as f64;
        }
        cur
    };
    for (s, e) in spans {
        while let Some(Reverse(end)) = running.peek().copied().filter(|end| end.0 <= s) {
            running.pop();
            reach(end, level, &mut in_flight);
            level -= 1;
        }
        let at = reach(s, level, &mut in_flight);
        level += 1;
        if level > peak {
            peak = level;
            peak_at = (s - t0) as f64 / 1000.0 + start_ms;
        }
        in_flight[at] = in_flight[at].max(level as f64);
        running.push(Reverse(e));
    }
    while let Some(Reverse(end)) = running.pop() {
        reach(end, level, &mut in_flight);
        level -= 1;
    }

    // the parts of each request's time, now that the lists above are let go
    // (all of them at once were 56 bytes a request)
    let (mut fb_sum, mut fb_of) = (0f64, 0f64);
    for r in records.iter().filter(|_| tl.is_some() && timed) {
        if let (Some(fb), Some(op)) = (r.first_byte_ms.get(), ops.get_mut(r.kind.as_str())) {
            let latency_ms = whole_ms(r);
            let fb = if fb.is_finite() {
                fb.clamp(0.0, reqlog::MAX_LATENCY_MS)
            } else {
                0.0
            };
            let whole = latency_ms.max(fb);
            // (none of a failure's: [`crate::profile::program_share`])
            let waited = crate::profile::program_share(r) > 0.0;
            let of = |ms: f32, most: f64| {
                if waited && ms > 0.0 {
                    (ms as f64).min(most)
                } else {
                    0.0
                }
            };
            let (sending, taking) = (of(r.waited.sending, fb), of(r.waited.taking, whole - fb));
            op.first_byte.push(fb - sending);
            op.rest.push(whole - fb - taking);
            op.program.push(sending + taking);
            fb_sum += fb - sending;
            fb_of += whole - sending - taking;
        }
    }

    // a run too short to have a second in has totals, not rates
    let short = wall_ms < SHORT_MS;
    let seconds = (!short).then_some(wall_ms / 1000.0);
    let per_bin = |v: &[f64]| v.iter().map(|x| x / bin_s).collect::<Vec<f64>>();
    let failed =
        counts.client + counts.server + counts.throttled + counts.transport + counts.injected;

    let fb_count: usize = ops.values().map(|o| o.first_byte.len()).sum();
    let mut cost_rows = Vec::with_capacity(ops.len());
    let mut kinds = Vec::new();
    for (name, mut o) in ops {
        cost_rows.push(CostRow {
            kind: name.to_string(),
            class: o.class,
            requests: o.requests,
            billed: o.billed,
            cost: o.cost,
            share: if amount > 0.0 { o.cost / amount } else { 0.0 },
        });
        if !o.first_byte.is_empty() {
            kinds.push(FirstByteRow {
                kind: name.to_string(),
                count: o.first_byte.len(),
                first_byte_ms: median(&mut o.first_byte),
                rest_ms: median(&mut o.rest),
                program_ms: median(&mut o.program),
            });
        }
    }
    cost_rows.sort_by(|a, b| {
        b.cost
            .total_cmp(&a.cost)
            .then(b.requests.cmp(&a.requests))
            .then(a.kind.cmp(&b.kind))
    });
    kinds.sort_by(|a, b| b.count.cmp(&a.count).then(a.kind.cmp(&b.kind)));

    // and what its body moved a second, once those are
    let mut moved: BTreeMap<(&str, usize), Vec<f64>> = BTreeMap::new();
    let mut moved_all: Vec<f64> = Vec::new();
    for r in records.iter().filter(|_| tl.is_some()) {
        let at_store_ms = took_ms(r);
        // a transfer: the body the operation is about, when it arrived whole
        let body = match r.kind.as_str() {
            "GetObject" | "GetPart" => r.response_bytes,
            "PutObject" | "UploadPart" => r.request_bytes,
            _ => None.into(),
        };
        if let Some(b) = body.get().filter(|b| *b >= TRANSFER_MIN)
            && at_store_ms > 0.0
            && !r.is_error()
        {
            let rate = b as f64 / MIB / (at_store_ms / 1000.0);
            moved
                .entry((r.kind.as_str(), size_bucket(b)))
                .or_default()
                .push(rate);
            moved_all.push(rate);
        }
    }

    let mut statuses: Vec<StatusRow> = statuses.into_values().collect();
    statuses.sort_by(|a, b| {
        b.count
            .cmp(&a.count)
            .then(a.status.cmp(&b.status))
            .then(a.code.cmp(&b.code))
    });

    let prefixes = if records.is_empty() {
        Vec::new()
    } else {
        prefix_stats(records, prices)
            .1
            .into_iter()
            .map(|p| PrefixRate {
                read_share: p.peak_reads as f64 / READS_PER_PREFIX as f64,
                write_share: p.peak_writes as f64 / WRITES_PER_PREFIX as f64,
                prefix: p.prefix,
                folders: p.folders,
                requests: p.requests,
                peak_reads: p.peak_reads,
                peak_writes: p.peak_writes,
            })
            .collect()
    };

    Signals {
        start_ms,
        timed,
        wall_ms,
        short,
        bin_ms,
        bins,
        rate: Rate {
            value: seconds.map(|s| records.len() as f64 / s),
            unit: "req/s",
            series: per_bin(&n),
            requests: records.len(),
        },
        errors: Errors {
            value: (!records.is_empty()).then_some(failed as f64 / records.len() as f64),
            unit: "share",
            series: (0..bins)
                .map(|i| client[i] + server[i] + throttled[i] + transport[i] + injected[i])
                .collect(),
            count: failed,
            counts,
            client,
            server,
            throttled,
            transport,
            injected,
            retries,
            retries_total,
            gave_up: given_up,
            failed_ms: (failed_ms > 0.0).then_some(failed_ms),
            transport_causes: transport_causes(records),
        },
        latency: Latency {
            value: whole50,
            unit: "ms",
            series: if timed { p50 } else { Vec::new() },
            p50_ms: whole50,
            p95_ms: whole95,
            p99_ms: whole99,
            p95: if timed { p95 } else { Vec::new() },
            p99: if timed { p99 } else { Vec::new() },
        },
        bytes: Bytes {
            value: seconds.map(|s| (up_bytes + down_bytes) as f64 / s),
            unit: "B/s",
            series: (0..bins).map(|i| (up[i] + down[i]) / bin_s).collect(),
            up_per_sec: seconds.map(|s| up_bytes as f64 / s),
            down_per_sec: seconds.map(|s| down_bytes as f64 / s),
            up: per_bin(&up),
            down: per_bin(&down),
            up_bytes,
            down_bytes,
            read_again: Some(crate::request::read_again(records)).filter(|&n| n > 0),
        },
        in_flight: InFlight {
            value: timed.then_some(peak as f64),
            unit: "requests",
            series: in_flight,
            peak,
            peak_at_ms: peak_at,
            mean,
        },
        first_byte: (fb_count > 0).then_some(FirstByte {
            share: if fb_of > 0.0 { fb_sum / fb_of } else { 0.0 },
            count: fb_count,
            kinds,
        }),
        sizes: Sizes {
            request: sent.buckets(),
            response: received.buckets(),
            throughput: moved
                .into_iter()
                .map(|((operation, bucket), mut v)| Throughput {
                    kind: operation.to_string(),
                    bucket: bucket_le(bucket),
                    count: v.len(),
                    mib_per_sec: median(&mut v),
                })
                .collect(),
            mib_per_sec: (!moved_all.is_empty()).then(|| median(&mut moved_all)),
        },
        statuses,
        cost: CostBy {
            amount,
            currency: prices.currency.clone(),
            operations: cost_rows,
        },
        prefixes,
        connections: connections(records),
        listing: listing(records),
    }
}

const BARS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
/// The width of a signal's line in the terminal.
pub const SPARK_COLUMNS: usize = 32;

/// What a column of a sparkline is of the slices it stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Column {
    /// Their mean: a rate.
    Mean,
    /// The most of them: a burst or a tail is not averaged away.
    Max,
}

/// A series as bars, [`Column::Max`] of the values each stands for.
pub fn sparkline(series: &[f64], columns: usize) -> String {
    sparkline_of(series, columns, Column::Max)
}

/// A series as `columns` bars at most: a series of fewer values is as wide
/// as it is (a bar for each, none stretched), a longer one has `how` of the
/// values each column stands for. Nothing is the lowest bar, anything at
/// all is above it.
pub fn sparkline_of(series: &[f64], columns: usize, how: Column) -> String {
    let len = series.len();
    if len == 0 || columns == 0 {
        return String::new();
    }
    let columns = columns.min(len);
    let drawn: Vec<f64> = (0..columns)
        .map(|c| {
            let a = c * len / columns;
            let b = ((c + 1) * len).div_ceil(columns).clamp(a + 1, len);
            let part = &series[a..b];
            match how {
                Column::Max => part.iter().copied().fold(0.0, f64::max),
                Column::Mean => part.iter().sum::<f64>() / part.len() as f64,
            }
        })
        .collect();
    let max = drawn.iter().copied().fold(0.0, f64::max);
    drawn
        .iter()
        .map(|v| {
            if *v <= 0.0 || max <= 0.0 {
                BARS[0]
            } else {
                BARS[1 + ((v / max * 7.0) as usize).min(6)]
            }
        })
        .collect()
}

fn paint(s: &str, code: &str, color: bool) -> String {
    if color {
        sonde_fmt::colour(code, s)
    } else {
        s.to_string()
    }
}

/// A length of time as sonde writes it: "0.4 ms", "12 ms", "2.35 s",
/// "2m 26s", "1h 40m" ([`sonde_fmt::duration`], the app's figures).
pub fn ms_text(v: f64) -> String {
    sonde_fmt::duration(v)
}

/// A count of bytes as sonde writes it: "0 B", "1.5 KiB", "512 MiB"
/// ([`sonde_fmt::bytes`], the app's figures).
pub fn bytes_text(b: f64) -> String {
    sonde_fmt::bytes_f64(b)
}

/// 1234567 as "1,234,567" ([`sonde_fmt::count`]).
pub fn count_text(n: usize) -> String {
    sonde_fmt::count(n as u64)
}

/// "1 request", "1,234 requests".
pub fn requests_text(n: usize) -> String {
    format!("{} request{}", count_text(n), if n == 1 { "" } else { "s" })
}

fn rate_text(v: f64) -> String {
    if v >= 100.0 {
        count_text(v.round() as usize)
    } else if v >= 10.0 {
        format!("{v:.1}")
    } else {
        format!("{v:.2}")
    }
}

fn percent(share: f64) -> String {
    let p = share * 100.0;
    if p > 0.0 && p < 0.1 {
        "<0.1%".into()
    } else if p < 10.0 && p.fract() != 0.0 {
        format!("{p:.1}%")
    } else if (99.5..100.0).contains(&p) {
        sonde_fmt::percent(share)
    } else {
        format!("{p:.0}%")
    }
}

/// The rows of each table `text` prints at most.
const TABLE_ROWS: usize = 4;
const PREFIX_ROWS: usize = 3;

/// The signals for a terminal: a line each for rate, errors, latency and
/// bytes with its series as a sparkline, then what is there to say of the
/// first byte, the cost by operation and the prefixes past half of S3's limit.
///
/// It follows a head line that has the requests, the time they took, the
/// failures and the lookups that found nothing: none of those is said again
/// here. This is the one place for the bytes, the most in flight and the
/// cost.
pub fn text(s: &Signals, color: bool) -> String {
    let mut out = String::new();
    if s.rate.requests == 0 {
        return out;
    }
    // a run under a second, or of a handful of requests, has its figures
    // and no line over its time
    let drawn = !s.short && s.rate.requests >= FEW;
    // the figures in one column, the lines under one another
    let mut line = |label: &str,
                    figure: String,
                    tone: Option<&str>,
                    series: &[f64],
                    how: Column,
                    rest: Vec<String>| {
        // (a long figure still stands apart from what follows it)
        let pad = " ".repeat(30usize.saturating_sub(figure.chars().count()).max(2));
        let figure = match tone {
            Some(t) => paint(&figure, t, color),
            None => figure,
        };
        // as wide as its slices, and the lines after it still in a column
        let (spark, gap) = if drawn {
            let spark = sparkline_of(series, SPARK_COLUMNS, how);
            let gap = " ".repeat(SPARK_COLUMNS - spark.chars().count());
            (spark, gap)
        } else {
            (String::new(), String::new())
        };
        let row = format!(
            "{}{figure}{pad}{spark}{gap}  {}",
            paint(&format!("{label:<9}"), "2", color),
            rest.join(" · ")
        );
        out.push_str(row.trim_end());
        out.push('\n');
    };
    // what a bar is, said when it stands for more than one slice
    let wide = s.bins > SPARK_COLUMNS;
    let bar = |what: &str| (drawn && wide).then(|| format!("a bar is {what}"));

    let mut rest: Vec<String> = Vec::new();
    if s.in_flight.peak > 1 {
        rest.push(format!("{} at once at most", count_text(s.in_flight.peak)));
    }
    rest.extend(bar("the mean of its slices"));
    line(
        "rate",
        match s.rate.value {
            Some(v) => format!("{} req/s", rate_text(v)),
            // (the head line has the requests and the time)
            None => "no rate: under a second".into(),
        },
        None,
        &s.rate.series,
        Column::Mean,
        rest,
    );

    let c = &s.errors.counts;
    let mut kinds: Vec<String> = [
        (c.client, "client"),
        (c.server, "server"),
        (c.throttled, "throttled"),
        (c.transport, "no answer"),
        (c.injected, "injected"),
    ]
    .iter()
    .filter(|(n, _)| *n > 0)
    .map(|(n, what)| format!("{} {what}", count_text(*n)))
    .collect();
    if s.errors.retries_total > 0 {
        kinds.push(format!(
            "{} {}",
            count_text(s.errors.retries_total as usize),
            if s.errors.retries_total == 1 {
                "retry"
            } else {
                "retries"
            }
        ));
    }
    let mut rest = vec![kinds.join(", ")];
    rest.retain(|k| !k.is_empty());
    if s.errors.count > 0 {
        rest.extend(bar("the most in its slices"));
    }
    line(
        "errors",
        if s.errors.count == 0 {
            "none".into()
        } else {
            format!(
                "{} ({})",
                percent(s.errors.value.unwrap_or(0.0)),
                count_text(s.errors.count)
            )
        },
        (s.errors.count > 0).then_some("31"),
        // no failure, no line of none
        if s.errors.count == 0 {
            &[]
        } else {
            &s.errors.series
        },
        Column::Max,
        rest,
    );

    match (s.latency.p50_ms, s.latency.p95_ms, s.latency.p99_ms) {
        (Some(p50), Some(p95), Some(p99)) => line(
            "latency",
            format!("p50 {}", ms_text(p50)),
            None,
            // the tail is what moves
            &s.latency.p95,
            Column::Max,
            [format!("p95 {}, p99 {}", ms_text(p95), ms_text(p99))]
                .into_iter()
                .chain(drawn.then(|| {
                    if wide {
                        "a bar is the highest p95 of its slices".into()
                    } else {
                        "a bar is a slice's p95".into()
                    }
                }))
                .collect(),
        ),
        // a log without times
        _ => line(
            "latency",
            "not recorded".into(),
            None,
            &[],
            Column::Max,
            Vec::new(),
        ),
    }

    // the one place for the bytes: every body, an error's answer too
    let totals = format!(
        "{} sent, {} received (error bodies too)",
        bytes_text(s.bytes.up_bytes as f64),
        bytes_text(s.bytes.down_bytes as f64)
    );
    let mut rest = Vec::new();
    let figure = match (s.bytes.up_per_sec, s.bytes.down_per_sec) {
        (Some(u), Some(d)) => {
            rest.push(totals);
            format!("↑ {}/s ↓ {}/s", bytes_text(u), bytes_text(d))
        }
        _ => {
            rest.push("error bodies too".into());
            format!(
                "{} sent, {} received",
                bytes_text(s.bytes.up_bytes as f64),
                bytes_text(s.bytes.down_bytes as f64)
            )
        }
    };
    rest.extend(bar("the mean of its slices"));
    line("bytes", figure, None, &s.bytes.series, Column::Mean, rest);

    let heading = |t: String| format!("{}\n", paint(&t, "1", color));
    let width = |names: &mut dyn Iterator<Item = &str>| {
        names
            .map(|n| n.chars().count())
            .max()
            .unwrap_or(0)
            .clamp("kind".len(), 40)
    };
    let more = |left: usize| {
        if left == 0 {
            String::new()
        } else {
            format!("  … and {} more\n", count_text(left))
        }
    };

    if let Some(fb) = &s.first_byte {
        let rows = &fb.kinds[..fb.kinds.len().min(TABLE_ROWS)];
        let w = width(&mut rows.iter().map(|k| k.kind.as_str()));
        out.push_str(&heading(format!(
            "first byte  {} of the time is the store's, before it",
            percent(fb.share)
        )));
        // (what the program took of them, where it took any; a recording
        // before 52.0 says none)
        let own = rows.iter().any(|k| k.program_ms >= 0.05);
        let last = |rest: &str, program: &str| match own {
            true => format!("{rest:<13}  {program}"),
            false => rest.to_string(),
        };
        out.push_str(&paint(
            &format!(
                "  {:<w$}  {:>9}  {:>10}  {}\n",
                "kind",
                "requests",
                "first byte",
                last("then the rest", "your program")
            ),
            "2",
            color,
        ));
        for k in rows {
            out.push_str(&format!(
                "  {:<w$}  {:>9}  {:>10}  {}\n",
                k.kind,
                count_text(k.count),
                ms_text(k.first_byte_ms),
                last(&ms_text(k.rest_ms), &ms_text(k.program_ms)),
            ));
        }
        out.push_str(&more(fb.kinds.len() - rows.len()));
    }

    let all_paid = s.cost.operations.iter().filter(|r| r.cost > 0.0).count();
    let paid: Vec<&CostRow> = s
        .cost
        .operations
        .iter()
        .filter(|r| r.cost > 0.0)
        .take(TABLE_ROWS)
        .collect();
    if !paid.is_empty() {
        let w = width(&mut paid.iter().map(|r| r.kind.as_str()));
        out.push_str(&heading(format!(
            "cost  {} for its requests",
            crate::program::money_text(s.cost.amount, &s.cost.currency)
        )));
        out.push_str(&paint(
            &format!(
                "  {:<w$}  {:>9}  {:>5}  {}\n",
                "kind", "requests", "share", "cost"
            ),
            "2",
            color,
        ));
        for r in &paid {
            out.push_str(&format!(
                "  {:<w$}  {:>9}  {:>5}  {}\n",
                r.kind,
                count_text(r.requests),
                percent(r.share),
                crate::program::money_text(r.cost, &s.cost.currency),
            ));
        }
        out.push_str(&more(all_paid - paid.len()));
    }

    let mut near: Vec<&PrefixRate> = s
        .prefixes
        .iter()
        .filter(|p| p.read_share >= 0.5 || p.write_share >= 0.5)
        .collect();
    near.sort_by(|a, b| {
        b.read_share
            .max(b.write_share)
            .total_cmp(&a.read_share.max(a.write_share))
    });
    near.truncate(PREFIX_ROWS);
    if !near.is_empty() {
        let w = width(&mut near.iter().map(|p| p.prefix.as_str()));
        out.push_str(&heading(format!(
            "prefixes past half of S3's limit ({} reads, {} writes a second)",
            count_text(READS_PER_PREFIX),
            count_text(WRITES_PER_PREFIX)
        )));
        for p in near {
            out.push_str(&format!(
                "  {:<w$}  {:>6} reads/s {:>5}  {:>6} writes/s {:>5}\n",
                p.prefix,
                count_text(p.peak_reads),
                percent(p.read_share),
                count_text(p.peak_writes),
                percent(p.write_share),
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::DateTime;
    use reqlog::Header;

    fn get(id: u64, at_ms: i64, key: &str, status: u16) -> Record {
        Record {
            id,
            time: DateTime::from_timestamp_millis(1_700_000_000_000 + at_ms).unwrap(),
            method: "GET".into(),
            kind: "GetObject".into(),
            bucket: Some("b".into()),
            key: Some(key.into()),
            status: Some(status),
            latency_ms: 5.0,
            ..Default::default()
        }
    }

    fn retries(records: &[Record]) -> u64 {
        signals(records, &RequestPrices::default())
            .errors
            .retries_total
    }

    /// `r` the first its connection carried, as the proxy marks it.
    fn opened(mut r: Record) -> Record {
        r.lists_mut()
            .response_headers
            .push(Header::new(reqlog::CONN_HEADER, reqlog::CONN_NEW));
        r
    }

    #[test]
    fn connections_are_counted_only_where_the_run_marked_them() {
        let prices = RequestPrices::default();
        // before 34.6.0 (or an imported log): none, not 0
        let old: Vec<Record> = (0..30).map(|i| get(i, i as i64 * 10, "k", 200)).collect();
        let s = signals(&old, &prices);
        assert_eq!(s.connections, None);
        assert!(
            serde_json::to_value(&s)
                .unwrap()
                .get("connections")
                .is_none()
        );
        let mut new = old.clone();
        new[0] = opened(new[0].clone());
        new[7] = opened(new[7].clone());
        assert_eq!(signals(&new, &prices).connections, Some(2));
    }

    #[test]
    fn a_200_whose_body_is_an_error_is_the_stores_failure() {
        let mut done = get(1, 0, "k", 200);
        done.kind = "CompleteMultipartUpload".into();
        reqlog::Answered {
            error: Some((
                "InternalError".into(),
                "<Error><Code>InternalError</Code></Error>".into(),
            )),
            not_deleted: None,
        }
        .mark(&mut done);
        let s = signals(
            &[done.clone(), get(2, 10, "k", 200)],
            &RequestPrices::default(),
        );
        assert_eq!((s.errors.count, s.errors.counts.server), (1, 1));
        // the summary says so too, by its code, and so does a run file's count
        let sum = crate::summary::summarize(&[done.clone()]);
        assert_eq!(sum.errors, 1);
        let header = crate::run::RunHeader::new("e", "http://e", "r", None);
        let mut c = crate::summary::Counter::default();
        c.line(serde_json::to_string(&done).unwrap().as_bytes());
        let mut d = crate::summary::Counter::default();
        d.record(&done);
        assert_eq!(c.finish(None, &header).errors, 1);
        assert_eq!(d.finish(None, &header).errors, 1);
    }

    /// 39.0: an imported log's times are to the second; the page and the
    /// app read its signals, and said "up to 2 at once" of it.
    #[test]
    fn a_run_timed_to_the_second_says_nothing_of_how_many_at_once() {
        let rs = [get(1, 0, "k", 200), get(2, 0, "j", 200)];
        let mut header = crate::run::RunHeader::new("aws", "", "", None);
        let prices = RequestPrices::default();
        assert_eq!(of_run(&rs, &prices, &header).in_flight.value, Some(2.0));
        header.whole_seconds = true;
        let s = of_run(&rs, &prices, &header);
        assert_eq!((s.in_flight.value, s.in_flight.mean), (None, None));
    }

    /// 34.7.0's figures: what failed attempts cost, why the store was not
    /// reached, what listings returned, the mean in flight.
    #[test]
    fn the_figures_a_run_has_are_said_and_none_it_has_not() {
        let prices = RequestPrices::default();
        let plain = [get(1, 0, "k", 200), get(2, 100, "j", 200)];
        let s = signals(&plain, &prices);
        assert_eq!((s.errors.failed_ms, s.listing.clone()), (None, None));
        assert!(s.errors.transport_causes.is_empty());
        let v = serde_json::to_value(&s).unwrap();
        assert!(v["errors"].get("failedMs").is_none() && v.get("listing").is_none());
        // two at once for 5 ms: one each, on average
        assert_eq!(s.in_flight.mean, Some(1.0));
        let mut both = plain.clone();
        both[1].time = both[0].time;
        assert_eq!(signals(&both, &prices).in_flight.mean, Some(2.0));
        // a 503 retried: its 40 ms are what retrying cost
        let mut failed = get(1, 0, "k", 503);
        failed.latency_ms = 40.0;
        let s = signals(&[failed, get(2, 100, "k", 200)], &prices);
        assert_eq!(s.errors.failed_ms, Some(40.0));
        // a listing and the keys it said
        let mut list = get(3, 0, "", 200);
        list.kind = "ListObjectsV2".into();
        list.lists_mut()
            .response_headers
            .push(Header::new(reqlog::KEYS_HEADER, "250"));
        let l = signals(&[list], &prices).listing.unwrap();
        assert_eq!((l.lists, l.keys), (1, 250));
        // a store not there: why, and where, once
        let lost = |id, at| {
            let mut r = get(id, at, "k", 200);
            r.status = None;
            r.rare_mut().transport_error = Some(
                "error sending request for url (http://127.0.0.1:9/b/k): client error (Connect): tcp connect error: Connection refused (os error 111)".into(),
            );
            r
        };
        assert_eq!(
            unreachable(&[lost(1, 0), lost(2, 10)], "http://127.0.0.1:9").as_deref(),
            Some(
                "sonde could not reach http://127.0.0.1:9: connection refused; `sonde endpoints test` says what is wrong"
            )
        );
        let s = signals(&[lost(1, 0), lost(2, 10)], &prices);
        assert_eq!(
            s.errors.transport_causes,
            [TransportCause {
                cause: "connection refused".into(),
                n: 2
            }]
        );
        assert!(
            unreachable(&[lost(1, 0), get(2, 10, "k", 200)], "u")
                .unwrap()
                .contains("(its first request)")
        );
        // reached first: a later one lost is a failure, not the store away
        assert_eq!(unreachable(&[get(1, 0, "k", 200), lost(2, 10)], "u"), None);
        // reached, but not whole: the program hung up mid-upload, or the
        // store's 200 body was cut: no "could not reach" (39.0)
        let mut hung = lost(1, 0);
        hung.rare_mut().transport_error = Some(
            "sonde could not read the request body: error reading a body from connection: end of file before message length reached".into(),
        );
        assert_eq!(unreachable(&[hung], "u"), None);
        let mut cut = get(1, 0, "k", 200);
        cut.first_byte_ms = Some(48.0).into();
        cut.rare_mut().transport_error = Some(
            "the response body was cut after 99433 bytes: error decoding response body".into(),
        );
        assert_eq!(unreachable(&[cut], "u"), None);
        assert_eq!(
            transport_cause("TLS handshake failed"),
            "TLS handshake failed"
        );
        // a URL in the error is not said: its key, its query, a signature
        assert_eq!(
            transport_cause("error sending request for url (https://h/b/k?X-Amz-Signature=abc)"),
            "error sending request"
        );
        assert_eq!(transport_cause("http://h/b/k"), "no answer");
    }

    /// A Complete answered 200 with an `<Error>`, sent again and answered
    /// well, was retried: nothing was given up on (34.6.0 said one was).
    #[test]
    fn a_200_error_retried_into_a_200_is_no_failure_given_up() {
        let complete = |id, at| {
            let mut r = get(id, at, "k", 200);
            r.method = "POST".into();
            r.kind = "CompleteMultipartUpload".into();
            r.lists_mut().query = vec![("uploadId".into(), "u1".into())];
            r
        };
        let mut failed = complete(1, 0);
        reqlog::Answered {
            error: Some((
                "InternalError".into(),
                "<Error><Code>InternalError</Code></Error>".into(),
            )),
            not_deleted: None,
        }
        .mark(&mut failed);
        let run = [failed.clone(), complete(2, 500)];
        assert_eq!(retries(&run), 1);
        assert!(gave_up(&run).iter().all(|g| !g));
        let s = signals(&run, &RequestPrices::default());
        assert_eq!((s.errors.count, s.errors.gave_up), (1, 0));
        // what `[check] max-errors` counts (`run_point`'s errors)
        // one the store did not take is not owed a retry: alone, given up
        let mut denied = complete(1, 0);
        reqlog::Answered {
            error: Some((
                "AccessDenied".into(),
                "<Error><Code>AccessDenied</Code></Error>".into(),
            )),
            not_deleted: None,
        }
        .mark(&mut denied);
        assert_eq!(gave_up(&[denied, complete(2, 500)]), vec![true, false]);
    }

    #[test]
    fn an_expired_token_sent_again_with_new_credentials_is_not_given_up() {
        let expired = |id, at, status| {
            let mut r = get(id, at, "k", status);
            reqlog::Answered {
                error: Some((
                    "ExpiredToken".into(),
                    "<Error><Code>ExpiredToken</Code></Error>".into(),
                )),
                not_deleted: None,
            }
            .mark(&mut r);
            r
        };
        for status in [400, 403] {
            let run = [expired(1, 0, status), get(2, 300, "k", 200)];
            assert_eq!(retries(&run), 1, "{status}");
            assert_eq!(gave_up(&run), vec![false, false], "{status}");
            let s = signals(&run, &RequestPrices::default());
            assert_eq!((s.errors.count, s.errors.gave_up), (1, 0));
            // never sent again: given up, as any failure
            assert_eq!(gave_up(&[expired(1, 0, status)]), vec![true]);
        }
    }

    #[test]
    fn a_retry_follows_its_failure_within_the_window_and_in_time_order() {
        // a 503, and the same read an hour later: not its retry
        assert_eq!(
            retries(&[get(1, 0, "k", 503), get(2, 3_600_000, "k", 200)]),
            0
        );
        // within the window it is
        assert_eq!(retries(&[get(1, 0, "k", 503), get(2, 59_000, "k", 200)]), 1);
        // a 408 asks for a retry as a 503 does
        assert_eq!(retries(&[get(1, 0, "k", 408), get(2, 100, "k", 200)]), 1);
        // a 501 does not
        assert_eq!(retries(&[get(1, 0, "k", 501), get(2, 100, "k", 200)]), 0);
        // the file's order is not the order of time: the read listed first
        // came after the failure
        assert_eq!(retries(&[get(2, 200, "k", 200), get(1, 0, "k", 503)]), 1);
        // and one that came before it is not its retry
        assert_eq!(retries(&[get(2, 200, "k", 503), get(1, 0, "k", 200)]), 0);
        // a request in flight when the failure was answered is another sender's
        let mut slow = get(2, 2, "k", 200);
        slow.latency_ms = 50.0;
        assert_eq!(retries(&[get(1, 0, "k", 503), slow]), 0);
    }

    #[test]
    fn another_range_of_the_object_is_another_request() {
        let ranged = |id, at, range: &str, status| {
            let mut r = get(id, at, "k", status);
            r.lists_mut()
                .request_headers
                .push(Header::new("range", range));
            r
        };
        assert_eq!(
            retries(&[
                ranged(1, 0, "bytes=0-9", 503),
                ranged(2, 10, "bytes=10-19", 206),
                ranged(3, 20, "bytes=20-29", 206),
            ]),
            0
        );
        assert_eq!(
            retries(&[
                ranged(1, 0, "bytes=0-9", 503),
                ranged(2, 10, "bytes=10-19", 206),
                ranged(3, 20, "bytes=0-9", 206),
            ]),
            1
        );
    }

    /// Where the SDK numbered its attempts, a retry is the next attempt of
    /// the same call, whatever the times say: a second call soon after a
    /// failure is not its retry, and a retry long after (an SDK's backoff
    /// past the window) is. Requests it did not number are read by time.
    #[test]
    fn an_sdks_numbered_attempts_are_read_as_it_numbered_them() {
        let attempt = |id, at, status, call: &str, n: u32| {
            let mut r = get(id, at, "k", status);
            let h = &mut r.lists_mut().request_headers;
            h.push(Header::new("amz-sdk-invocation-id", call));
            h.push(Header::new(
                "amz-sdk-request",
                format!("attempt={n}; max=3"),
            ));
            r
        };
        // two calls, the second right after the first failed: no retry
        assert_eq!(
            retries(&[attempt(1, 0, 503, "a", 1), attempt(2, 100, 200, "b", 1)]),
            0
        );
        // one call's second attempt, past the window: its retry
        assert_eq!(
            retries(&[attempt(1, 0, 503, "a", 1), attempt(2, 90_000, 200, "a", 2)]),
            1
        );
        // three attempts of one call at a steady pace: two retries, no poll
        let three = [
            attempt(1, 0, 503, "a", 1),
            attempt(2, 1_000, 503, "a", 2),
            attempt(3, 2_000, 200, "a", 3),
        ];
        assert_eq!(retries(&three), 2);
        let gave = gave_up(&three);
        assert!(gave.iter().all(|g| !g));
        // a call whose last attempt failed is given up on, once
        let lost = [attempt(1, 0, 503, "a", 1), attempt(2, 1_000, 503, "a", 2)];
        assert_eq!(gave_up(&lost), vec![false, true]);
        // requests no SDK numbered, beside them, read by their times
        assert_eq!(retries(&[get(1, 0, "k", 503), get(2, 100, "k", 200)]), 1);
        // one attempt is the retry of one failure: a failure sent twice under
        // one number, then its next, is two retries, none given up (34.3
        // linked the next to both)
        let twice = [
            attempt(1, 0, 503, "a", 1),
            attempt(2, 1_000, 503, "a", 1),
            attempt(3, 2_000, 200, "a", 2),
        ];
        assert_eq!(retries(&twice), 2);
        assert!(gave_up(&twice).iter().all(|g| !g));
        // an SDK that sends again under the same number: still its retry
        let same = [attempt(1, 0, 503, "a", 1), attempt(2, 1_000, 200, "a", 1)];
        assert_eq!(retries(&same), 1);
        assert!(gave_up(&same).iter().all(|g| !g));
        // the largest number an attempt can say is read, not added to
        assert_eq!(retries(&[attempt(1, 0, 503, "a", u32::MAX)]), 0);
        assert_eq!(attempt_of(&get(1, 0, "k", 200)), None);
    }

    #[test]
    fn a_poll_of_a_key_that_keeps_failing_is_not_a_run_of_retries() {
        // five polls a second apart, each answered 503
        let poll: Vec<Record> = (0..5)
            .map(|i| get(i + 1, i as i64 * 1000, "job", 503))
            .collect();
        assert_eq!(retries(&poll), 0);
        // an SDK backing off: the waits grow
        let backoff = [
            get(1, 0, "job", 503),
            get(2, 300, "job", 503),
            get(3, 900, "job", 503),
            get(4, 2100, "job", 503),
            get(5, 4500, "job", 200),
        ];
        assert_eq!(retries(&backoff), 4);
        // two failures and the answer: too few to call a poll
        assert_eq!(
            retries(&[
                get(1, 0, "job", 503),
                get(2, 1000, "job", 503),
                get(3, 2000, "job", 200)
            ]),
            2
        );
        // attempts in quick step are a fixed backoff, not a poll
        let quick: Vec<Record> = (0..5)
            .map(|i| get(i + 1, i as i64 * 20, "job", 503))
            .collect();
        assert_eq!(retries(&quick), 4);
    }

    #[test]
    fn a_run_under_a_second_has_totals_and_no_rate() {
        let mut one = get(1, 0, "k", 200);
        one.latency_ms = 2.0;
        one.response_bytes = Some(10).into();
        let s = signals(std::slice::from_ref(&one), &RequestPrices::default());
        assert!(s.short);
        assert_eq!(
            (s.rate.value, s.bytes.value, s.bytes.down_per_sec),
            (None, None, None)
        );
        assert_eq!(s.rate.requests, 1);
        let said = text(&s, false);
        let rate = said.lines().next().unwrap();
        // the head line has the requests and the time: not said again
        assert_eq!(rate, "rate     no rate: under a second", "{said}");
        assert!(
            !said.contains("req/s") && !said.contains("1 request"),
            "{said}"
        );
        assert!(said.contains("0 B sent, 10 B received"), "{said}");
        let spark = |said: &str| said.chars().any(|c| ('▁'..='█').contains(&c));
        // under a second: no line over its time
        assert!(!spark(&said) && !said.contains("a bar is"), "{said}");
        // a run of a second and more has its rate
        let long = [get(1, 0, "k", 200), get(2, 1995, "k", 200)];
        let s = signals(&long, &RequestPrices::default());
        assert!(!s.short);
        assert_eq!(s.rate.value, Some(1.0));
        let said = text(&s, false);
        assert!(said.starts_with("rate     1.00 req/s"), "{said}");
        assert!(
            !said.contains("2 requests") && !said.contains("2.0 s"),
            "{said}"
        );
        // no failure: no line drawn for none
        let errors = said.lines().nth(1).unwrap();
        assert_eq!(errors, "errors   none");
        // two requests: no shape over the time to draw either
        assert!(!spark(&said) && !said.contains("a bar is"), "{said}");
        // twenty over two seconds have one
        let many: Vec<Record> = (0..FEW as u64)
            .map(|i| get(i + 1, i as i64 * 100, "k", 200))
            .collect();
        let said = text(&signals(&many, &RequestPrices::default()), false);
        assert!(spark(&said), "{said}");
        assert!(
            said.contains("a bar is the highest p95 of its slices"),
            "{said}"
        );
        let few = &many[..FEW - 1];
        let said = text(&signals(few, &RequestPrices::default()), false);
        assert!(!spark(&said), "{said}");
    }

    #[test]
    fn a_latency_no_request_can_have_is_clamped_everywhere_alike() {
        let mut neg = get(1, 0, "k", 200);
        neg.latency_ms = -5.0;
        let mut absurd = get(2, 10, "k", 200);
        absurd.latency_ms = 1e12;
        let ok = get(3, 20, "k", 200);
        let s = signals(&[neg, absurd, ok], &RequestPrices::default());
        // a day at most, in the figures as on the timeline
        assert_eq!(s.latency.p99_ms, Some(reqlog::MAX_LATENCY_MS));
        assert_eq!(s.latency.p50_ms, Some(5.0));
        let slice_max = s.latency.p99.iter().copied().fold(0.0, f64::max);
        assert_eq!(slice_max, reqlog::MAX_LATENCY_MS);
        assert!(s.latency.series.iter().all(|v| *v >= 0.0));
    }

    #[test]
    fn a_sparkline_is_as_wide_as_its_slices_and_a_bar_is_their_mean_or_their_most() {
        // fewer values than columns: a bar each, none stretched
        assert_eq!(sparkline_of(&[0.0, 8.0], 4, Column::Mean), "▁█");
        assert_eq!(sparkline(&[0.0, 8.0, 4.0], 32), "▁█▅");
        // more: the mean for a rate, the most for a tail
        let series = [0.0, 8.0, 4.0, 4.0];
        assert_eq!(sparkline_of(&series, 2, Column::Mean), "██");
        assert_eq!(sparkline_of(&series, 2, Column::Max), "█▅");
    }

    #[test]
    fn the_tables_have_headings_and_say_what_they_left_out() {
        let ops = [
            "GetObject",
            "PutObject",
            "HeadObject",
            "DeleteObject",
            "CopyObject",
            "ListObjectsV2",
        ];
        let records: Vec<Record> = ops
            .iter()
            .enumerate()
            .map(|(i, op)| {
                let mut r = get(i as u64, i as i64 * 400, "k", 200);
                r.kind = (*op).into();
                r.method = if *op == "GetObject" { "GET" } else { "PUT" }.into();
                r.first_byte_ms = Some(2.0).into();
                r
            })
            .collect();
        let said = text(&signals(&records, &RequestPrices::default()), false);
        assert!(
            said.contains("  kind           requests  first byte  then the rest\n"),
            "{said}"
        );
        assert!(said.contains("  … and 2 more\n"), "{said}");
        assert!(said.contains("requests  share  cost\n"), "{said}");
    }

    #[test]
    fn bytes_are_written_on_one_ladder() {
        assert_eq!(crate::episode::human_bytes(2048), "2.0 KiB");
        assert_eq!(crate::episode::human_bytes(5 << 50), "5.0 PiB");
        assert_eq!(bytes_text(0.0), "0 B");
        assert_eq!(bytes_text(1536.0), "1.5 KiB");
        // whole from 100 of a unit, as the app writes them; PiB the last
        assert_eq!(bytes_text(600_000.0 * 1024f64.powi(4)), "586 PiB");
        assert_eq!(bytes_text(3.0 * 1024f64.powi(6)), "3,072 PiB");
    }
}
