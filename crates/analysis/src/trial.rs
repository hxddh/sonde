//! A trial: one run of a program under a fault scenario, and what the
//! program did about it, read from what the store (and sonde in its place)
//! saw. "Survived" claims only what can be seen from here: every failed
//! request was sent again, nothing more was left behind than a clean run
//! leaves, and the program exited as its clean run did.
//!
//! A retry is counted against the clean run. A request is named by
//! [`sonde_proxy::fault::identity`]; the clean run says how many times the program
//! means to send each. A failed write was sent again only if the trial run
//! got at least that many answers for it: a program that writes `state`,
//! waits and writes `state` again did not retry its first write because a
//! second one followed. A failed read was made good by any answer after it;
//! when the clean run reads the key more than once (a poll), that answer is
//! called a retry only if it came sooner than the program's own rhythm, and
//! "read again later" otherwise: which of the two it was cannot be seen.
//! A call the SDK numbered and gave up on (its next request another call)
//! is given up when the program got fewer answers of it than its clean
//! run: the answers after it were its other calls'.
//!
//! Each run of a trial is given a place of its own by its name (`{trial}`,
//! `SONDE_TRIAL`: `clean`, then the scenario's), so the two runs' keys
//! differ by that name. A trial's request is the clean run's that is the
//! same as written, else the one it [`fits`]: the same with the scenario's
//! name, in some of the places it stands as a whole word, in the clean run's
//! place, and nothing else different. Which places those are is read from
//! the two keys, never from the command: `etl-slowdown/clean/state` is
//! `etl-clean/clean/state`, whose second `clean` is the program's own word
//! in both runs, and a scenario named `error` leaves `errors/x` alone.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use reqlog::Record;
use serde::{Deserialize, Serialize};

use crate::episode::{code_of, episodes, observations, retryable};
use crate::program::ms_text;
use sonde_proxy::fault::{Condition, commit_family, condition_of, identity, identity_of};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Standing {
    /// Every fault was retried, the exit is the clean run's, nothing left.
    Survived,
    /// It left its clean run's data, and beside it objects of a kind its
    /// clean run never reads whole: more of what a killed run had begun, or
    /// what a refused delete did not take (48.0). Nothing of its own reads
    /// them as data; whether another program does, its requests cannot say.
    Leftovers,
    /// `denied` alone (50.0): refused a request for good it went on, its data
    /// short, and wrote what failed on its output. Whoever reads that
    /// knows; its exit code does not say so.
    Told,
    /// It finished, but gave up on a read or left something behind.
    Degraded,
    /// It exited with an error, or dropped a write and said nothing.
    Broke,
    /// What it left could not be held against the clean run's: contents
    /// that differ from run to run, or a table's commit more, which is right
    /// for a program that overwrites and wrong for one that appends (44.0).
    Unclear,
    /// The scenario met no request (nothing to complete, nothing to write).
    Untested,
    /// The recording policy refused what the program did under the
    /// scenario (and not in its clean run): what it would have done, the
    /// requests cannot say. Never "broke".
    Refused,
}

impl Standing {
    /// Makes it `to` when that is worse: a reason never lowers what an
    /// earlier one found (broke stays broke).
    fn raise(&mut self, to: Standing) {
        let worse = |s: Standing| match s {
            Standing::Survived => 0,
            Standing::Untested => 1,
            Standing::Leftovers => 2,
            Standing::Told => 3,
            Standing::Unclear => 4,
            Standing::Degraded => 5,
            Standing::Broke => 6,
            Standing::Refused => 7,
        };
        if worse(to) > worse(*self) {
            *self = to;
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Standing::Survived => "survived",
            Standing::Leftovers => "leftovers",
            Standing::Told => "told",
            Standing::Degraded => "degraded",
            Standing::Broke => "broke",
            Standing::Unclear => "unclear",
            Standing::Untested => "untested",
            Standing::Refused => "refused",
        }
    }
}

/// The request a verdict turns on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Where {
    pub kind: String,
    /// `bucket/key`, or the bucket and what was listed.
    pub key: String,
    /// The line of the program that sent it, when the run named callers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caller: Option<String>,
}

/// A sentence as a phrase: a key of [`crate::phrase`] and its arguments,
/// for the app to say in the reader's language.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Said {
    pub key: String,
    #[serde(default)]
    pub args: BTreeMap<String, String>,
}

impl Said {
    pub(crate) fn new(key: &str, args: &[(&str, String)]) -> Said {
        Said {
            key: key.into(),
            args: args
                .iter()
                .map(|(k, v)| (k.to_string(), v.clone()))
                .collect(),
        }
    }

    /// The sentence in English.
    pub fn en(&self) -> String {
        crate::phrase::en_of(&self.key, &self.args)
    }
}

/// What one scenario did to one program.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Trial {
    pub scenario: String,
    pub about: String,
    /// The attempts in a row it failed at each request, when it was asked
    /// to press harder than once (`slowdown:3`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub times: Option<u32>,
    pub standing: Standing,
    /// The program's exit code under the scenario, and without it.
    pub exit: i32,
    pub clean_exit: i32,
    /// Requests sonde failed in the store's place (bodies cut and races
    /// lost among them).
    pub faults: usize,
    /// Of those, the ones the program sent again (see the module's note).
    pub retried: usize,
    /// Of the faults, the ones no retry is owed for: a 404, a 403, a 501
    /// (any answer [`crate::episode::retryable`] does not call for another
    /// attempt), a request the clean run itself never got an answer for, and
    /// the races `yielded`. Neither retried nor dropped.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub not_retryable: usize,
    /// Failed reads of a key the clean run reads more than once, answered
    /// later: a retry or the program's next round, not told apart.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub read_again: usize,
    /// Reads and writes it never sent again.
    pub dropped_reads: usize,
    pub dropped_writes: usize,
    /// Of the dropped writes, the ones the store made all the same: their
    /// answer was lost, and the program did not ask again.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub lost_writes: usize,
    /// Writes whose answer was lost, not sent again, and whose key the
    /// program then read (more often than its clean run reads it): it
    /// asked the store, which had made them. Neither retried nor dropped.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub checked: usize,
    /// Uploads whose completion the store made, its answer lost, that the
    /// program started again from their first part.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub reuploaded: usize,
    /// Requests a stall held before their first byte
    /// ([`sonde_proxy::fault::STALL_MS`]); of them, the ones the program waited
    /// out instead of cutting short and sending again.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub held: usize,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub waited: usize,
    /// Keys this run wrote that a listing left out; of them, the ones a
    /// later listing showed (`relisted`), the ones the program then never
    /// read as its clean run did (`missed`), and the ones it wrote again
    /// (`rewrote`).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub stale: usize,
    /// Objects a listing left out as if they had come after it; of them, the
    /// ones a later listing showed (`relisted`), and the ones none could, for
    /// it went on from a key past them (`missed`).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub late: usize,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub relisted: usize,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub missed: usize,
    /// Objects another writer stored again between a look at them and what
    /// went by it (`other-writer`); of them, those the program then wrote
    /// over, deleted or read on in pieces with no condition, and those whose
    /// condition was refused and that it read again.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub others: usize,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub unasked: usize,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub looked_again: usize,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub rewrote: usize,
    /// Downloads whose body sonde cut short; of them, the ones made good by
    /// a read from the cut on (`resumed`) and by a read of the whole again
    /// (`reread`). The rest were taken as they came.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub cut: usize,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub resumed: usize,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub reread: usize,
    /// Conditional writes answered 412 though they would have won.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub races: usize,
    /// Of the races, the ones whose write the store had made (sonde let it
    /// through) and which the program read back and did not write again,
    /// making every other commit it meant to: the store holds what the
    /// clean run's holds. Whether the program knew its own write, or would
    /// have gone on the same over another writer's, the requests do not say.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub read_back: usize,
    /// Of the races, creates (`If-None-Match: *`) of a key that is no
    /// table's log (a marker, a lock) that the program took as made, and
    /// did not write over: the store has the key (sonde let it through), as
    /// the program believes. Among `not_retryable`.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub yielded: usize,
    /// A SlateDB writer that lost its race stopped and wrote nothing more:
    /// fenced, as the format means it. Its exit is not held against it.
    #[serde(default, skip_serializing_if = "is_false")]
    pub fenced: bool,
    /// The most attempts at one request: its failures in a row, and the
    /// attempt that followed them.
    pub attempts: u32,
    /// The waits before a retry, in milliseconds: shortest, median, longest.
    /// Only waits within one sender: none for a request several senders
    /// had in flight at once (whose next attempt is whose cannot be seen).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backoff_ms: Option<[f64; 3]>,
    /// Whether the waits before one attempt number differ enough to be
    /// jittered (retries in step make a throttled store's load arrive in
    /// waves). Not said with fewer than four waits before the same attempt,
    /// nor of waits under [`JITTER_FLOOR_MS`] (`jitter_too_short`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jitter: Option<bool>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub jitter_too_short: bool,
    /// The retry mode the program's SDK says in its user agent
    /// (`cfg/retry-mode#standard`): `standard`, `adaptive`, `legacy`; the
    /// one most of its requests say. None when it does not say (Go v2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_mode: Option<String>,
    /// Why failed requests stopped being sent again, where the requests
    /// tell it apart: retries off, a retry quota run out, or the attempts
    /// used up ([`RetriesStopped`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retries_stopped: Option<RetriesStopped>,
    /// The longest wait a failure's answer asked for (`x-amz-retry-after`,
    /// in milliseconds: sonde asks for [`sonde_proxy::fault::RETRY_AFTER_MS`]
    /// on each 503 SlowDown and 429 it answers; or `Retry-After`), and the
    /// retries sent sooner than their answer asked (by a tenth or more;
    /// within one sender; by an SDK known to wait as asked).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_after_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub retry_after_early: usize,
    /// Requests under the scenario and in the clean run.
    pub requests: usize,
    pub clean_requests: usize,
    /// Requests the scenario delayed (and did not fail).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub delayed: usize,
    /// How long the run took, and the clean run, in milliseconds: the
    /// command's own time when `sonde run` measured it, else from the first
    /// request to the last answer.
    #[serde(default)]
    pub wall_ms: f64,
    #[serde(default)]
    pub clean_wall_ms: f64,
    /// Multipart uploads left unfinished, beyond the clean run's.
    pub left_uploads: usize,
    /// Writes the store made twice: made, their answer lost, made again.
    /// Not deletes (a delete made twice removed once), nor creates sent
    /// with `If-None-Match: *` (the store was asked not to).
    pub wrote_twice: usize,
    /// A trial of the data's figures (`crash`, `two-copies`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<crate::data::Data>,
    /// Why it is not "survived", where and what to change: kept with the
    /// verdict, said as a finding of the clean run ([`findings`]), never in
    /// the verdicts a command writes ([`Trial::verdict`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finding: Option<TrialFinding>,
    /// The trial's own run: its file's name in the clean run's `trials/`
    /// folder ([`run_path`] gives the path).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
    /// The scenario's verdicts for the program, oldest first, up to this
    /// one ([`with_history`]): given when shown, not kept with the run.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub history: Vec<Seen>,
}

/// What a scenario not survived found: why, the request it turned on and
/// what to change there. Said as a finding of the clean run ([`findings`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrialFinding {
    /// Why it is not "survived": each reason a sentence of phrases.
    pub why: Vec<Vec<Said>>,
    /// The request the verdict turns on: the first write never sent again,
    /// the first body taken cut, the first race not run again, else the
    /// first read given up or (when only the exit differs) the last request
    /// that failed.
    #[serde(rename = "where", default, skip_serializing_if = "Option::is_none")]
    pub at: Option<Where>,
    /// The SDK that sent it, by its user agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sdk: Option<String>,
    /// What to change (`trial.advice.*`), where the requests say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub advice: Option<Said>,
    /// Each line of the program that sent a request like `where`'s, given
    /// up (each read given up, each write never sent again), with how
    /// many: `where`'s first (41.0: only its own was named, and an agent
    /// fixed that line alone). Empty where the run named no callers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub callers: Vec<(String, usize)>,
}

/// Why a program stopped sending failed requests again, as its requests
/// tell it ([`Trial::retries_stopped`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RetriesStopped {
    /// It sent none again: its retries are off.
    Off,
    /// It sent the first failures again and, from one on, nearly none of
    /// those after: as when an SDK's retry quota runs out (500 tokens a
    /// client in botocore's, Java v2's and Go v2's standard and adaptive
    /// modes; a retry spends 5 after a throttle, 14 after another error).
    /// More attempts do not help.
    Quota,
    /// It gave each up after the same number of attempts.
    Attempts,
}

/// Why the owed failures stopped being sent again ([`stopped_of_one`]),
/// read of each client apart (its SDK and retry mode, by its user agent):
/// that of the client most of the failures given up are of. A program
/// whose first client retries and whose second does not is no quota run
/// out (38.0's review), and its advice is the second's: turn retries on.
fn stopped(outcomes: &[(&Record, Option<u32>)]) -> Option<(RetriesStopped, [usize; 2])> {
    let mut by_client: BTreeMap<(Option<String>, Option<String>), Vec<(&Record, Option<u32>)>> =
        BTreeMap::new();
    for &(r, d) in outcomes {
        let client = (
            sonde_proxy::callers::sdk(r),
            sonde_proxy::callers::retry_mode_of(r),
        );
        by_client.entry(client).or_default().push((r, d));
    }
    let drops = |o: &[(&Record, Option<u32>)]| o.iter().filter(|(_, d)| d.is_some()).count();
    // (most given up; of as many, the one whose first is sent first)
    let mut groups: Vec<_> = by_client.into_values().collect();
    for g in &mut groups {
        g.sort_by_key(|(r, _)| (r.time, r.id));
    }
    groups
        .iter_mut()
        .filter(|g| drops(g) > 0)
        .min_by_key(|g| (std::cmp::Reverse(drops(g)), (g[0].0.time, g[0].0.id)))
        .and_then(|g| stopped_of_one(g))
}

/// Why one client's owed failures stopped being sent again, from what
/// became of each in the order sent (None: sent again, a failure's first
/// attempt only; `Some(n)`: given up after `n` attempts in a row), with the
/// figures its advice says: for a quota, the failures sent again before it
/// and those not sent after it; for the attempts, how many.
fn stopped_of_one(outcomes: &mut [(&Record, Option<u32>)]) -> Option<(RetriesStopped, [usize; 2])> {
    outcomes.sort_by_key(|(r, _)| (r.time, r.id));
    let drops: Vec<u32> = outcomes.iter().filter_map(|(_, d)| *d).collect();
    let first = *drops.first()?;
    if outcomes.iter().all(|(_, d)| d.is_some()) {
        return drops
            .iter()
            .all(|&n| n == 1)
            .then_some((RetriesStopped::Off, [0, drops.len()]));
    }
    // sent again, and then, from a failure never sent again on, hardly
    // any: what was retried before is not retried now
    if let Some(at) = outcomes.iter().position(|(_, d)| *d == Some(1)) {
        let before = outcomes[..at].iter().filter(|(_, d)| d.is_none()).count();
        let after = &outcomes[at..];
        let cold = after.iter().filter(|(_, d)| *d == Some(1)).count();
        if before >= 2 && cold >= 2 && cold * 5 >= after.len() * 4 {
            return Some((RetriesStopped::Quota, [before, cold]));
        }
    }
    (first >= 2 && drops.iter().all(|&n| n == first))
        .then_some((RetriesStopped::Attempts, [first as usize, drops.len()]))
}

/// The retry mode most of a run's requests say in their user agent
/// ([`sonde_proxy::callers::retry_mode`]).
fn retry_mode_in(run: &[Record]) -> Option<String> {
    let mut n: BTreeMap<String, usize> = BTreeMap::new();
    for m in run.iter().filter_map(sonde_proxy::callers::retry_mode_of) {
        *n.entry(m).or_default() += 1;
    }
    n.into_iter().rev().max_by_key(|(_, k)| *k).map(|(m, _)| m)
}

/// Whether the SDK that sent `r` is known to wait as a failure's
/// `x-amz-retry-after` asks, by its version in the user agent: each did
/// from its 2026 retry defaults (D-654; the tracking issues in
/// `docs/trials.md`): botocore 1.44.0 (boto3; 1.43.3 to 1.44 only when
/// opted in, which the agent does not say), the AWS CLI 2.40.0, Go v2
/// 1.48.0, Java v2 2.58.0, JS v3 3.1166.0 and the Python SDK v4, and not in
/// a legacy mode. Rust's waits from a behaviour version its agent does not
/// say: unknown, not held to it. A plain `Retry-After` (seconds) only JS
/// v3 is read to honour (`StandardRetryStrategy`).
fn honours_retry_after(r: &Record, amz: bool) -> bool {
    use sonde_proxy::callers::version_of;
    let from = |product: &str, v: [u32; 3]| version_of(r, product).map(|x| x >= v);
    let legacy = sonde_proxy::callers::retry_mode_of(r).as_deref() == Some("legacy");
    let js = from("aws-sdk-js", [3, 1166, 0]);
    if !amz {
        return js == Some(true);
    }
    let cli = version_of(r, "aws-cli").filter(|v| v[0] >= 2);
    let known = if cli.is_some() {
        from("aws-cli", [2, 40, 0])
    } else {
        js.or_else(|| from("aws-sdk-go-v2", [1, 48, 0]))
            .or_else(|| from("aws-sdk-java", [2, 58, 0]))
            .or_else(|| from("botocore", [1, 44, 0]))
            .or_else(|| from("boto3", [1, 44, 0]))
            .or_else(|| version_of(r, "aws-sdk-python").map(|_| true))
    };
    known == Some(true) && !legacy
}

/// The wait a failure's answer asked for, in milliseconds, and whether by
/// `x-amz-retry-after` (AWS's, in ms) or by the standard `Retry-After`
/// (seconds or a date: Ceph 21.2's rate limits).
fn asked_wait(r: &Record) -> Option<(u64, bool)> {
    if let Some(ms) = response_header(r, "x-amz-retry-after").and_then(|v| v.parse().ok()) {
        return Some((ms, true));
    }
    let v = response_header(r, "retry-after")?;
    let ms = match v.parse::<u64>() {
        Ok(secs) => secs.saturating_mul(1000),
        Err(_) => {
            let at = chrono::DateTime::parse_from_rfc2822(v).ok()?;
            ms_between(end_of(r), at.with_timezone(&chrono::Utc)).max(0.0) as u64
        }
    };
    Some((ms, false))
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// Under it a wait is the machine's timing as much as the program's: no
/// jitter is read from waits this short.
pub const JITTER_FLOOR_MS: f64 = 50.0;

fn response_header<'a>(r: &'a Record, name: &str) -> Option<&'a str> {
    r.response_headers()
        .iter()
        .find(|h| h.name.eq_ignore_ascii_case(name))
        .map(|h| h.value.trim())
}

/// Whether sonde failed this request (a delay is injected too, and is not
/// a failure).
pub fn faulted(r: &Record) -> bool {
    r.rare().injected.is_some() && response_header(r, "x-sonde-fault").is_some()
}

/// What the store answered a request whose answer sonde lost.
pub fn store_status(r: &Record) -> Option<u16> {
    response_header(r, "x-sonde-store-status").and_then(|v| v.parse().ok())
}

/// The store did what was asked, and the program was told it failed.
fn lost_answer(r: &Record) -> bool {
    store_status(r).is_some_and(|s| (200..300).contains(&s))
}

fn is_write(r: &Record) -> bool {
    matches!(r.method.as_str(), "PUT" | "POST" | "DELETE")
}

/// A download whose body sonde cut short.
fn cut_body(r: &Record) -> bool {
    faulted(r) && response_header(r, sonde_proxy::CUT_HEADER).is_some()
}

/// A listing sonde left keys out of ([`sonde_proxy::fault::Effect::StaleList`]):
/// the keys, as the listing wrote them.
fn hidden(r: &Record) -> Vec<&str> {
    if !faulted(r) {
        return Vec::new();
    }
    r.response_headers()
        .iter()
        .filter(|h| {
            h.name
                .eq_ignore_ascii_case(sonde_proxy::fault::HIDDEN_HEADER)
        })
        .map(|h| h.value.as_str())
        .collect()
}

/// A request a fault held that the program stopped waiting for.
fn given_up(r: &Record) -> bool {
    faulted(r) && response_header(r, sonde_proxy::fault::GIVEN_UP_HEADER).is_some()
}

/// A conditional write sonde answered 412.
fn lost_race(r: &Record) -> bool {
    faulted(r) && r.status == Some(412) && is_write(r) && condition_of(r).is_some()
}

/// Whether `r` left its mark in what a trial's run leaves
/// ([`crate::left::left_where`]): the store made it, or it is a write sonde
/// answered 412 in the store's place, which the program was right to take
/// as there. Not a delete so refused: it took nothing away, and the object
/// stands.
fn left_made(r: &Record) -> bool {
    crate::left::made(r)
        || (lost_race(r) && !matches!(r.kind.as_str(), "DeleteObject" | "DeleteObjects"))
}

/// The program got the store's own answer, and not one that asks for
/// another attempt ([`retryable`]): a 404, a 412 or a 501 is an answer, a
/// 503 or a 400 RequestTimeout is not.
fn answered(r: &Record) -> bool {
    !faulted(r) && r.status.is_some() && !retryable(r)
}

fn done(r: &Record) -> bool {
    answered(r) && r.status.is_some_and(|s| (200..300).contains(&s)) && !r.is_error_in_2xx()
}

/// Whether a failed request is one a program should send again
/// ([`retryable`]: the rule the retries read from a run and the signals
/// go by, status and code). A 404 or a 501 is the answer, however often it
/// is asked.
fn retry_owed(r: &Record) -> bool {
    r.status.is_none() || retryable(r)
}

/// Whether `next` is the SDK's next attempt at `r`'s call, as the SDK
/// numbered them (`amz-sdk-request: attempt=2`, the same
/// `amz-sdk-invocation-id`): `Some(false)` for another call (the program's
/// next one, a list made again), None when either is unnumbered.
fn next_attempt(r: &Record, next: &Record) -> Option<bool> {
    fn attempt(x: &Record) -> Option<(Option<&str>, u32)> {
        let header = |n: &str| {
            x.request_headers()
                .iter()
                .find(|h| h.name.eq_ignore_ascii_case(n))
                .map(|h| h.value.trim())
                .filter(|v| !v.is_empty())
        };
        let n: u32 = header("amz-sdk-request")?
            .split(';')
            .find_map(|p| p.trim().strip_prefix("attempt="))?
            .trim()
            .parse()
            .ok()?;
        Some((header("amz-sdk-invocation-id"), n))
    }
    let ((a, n), (b, m)) = (attempt(r)?, attempt(next)?);
    // (a lean record keeps no id of a call of one attempt)
    Some(m > n && (a.is_none() || b.is_none() || a == b))
}

/// The calls a program made of a request: its distinct
/// `amz-sdk-invocation-id`s, and each attempt that carries none as one.
fn calls(group: &[&Record]) -> usize {
    let mut ids = BTreeSet::new();
    let mut unnamed = 0;
    for r in group {
        match r
            .request_headers()
            .iter()
            .find(|h| h.name.eq_ignore_ascii_case("amz-sdk-invocation-id"))
            .map(|h| h.value.trim())
            .filter(|v| !v.is_empty())
        {
            Some(id) => {
                ids.insert(id);
            }
            None => unnamed += 1,
        }
    }
    ids.len() + unnamed
}

fn unfinished_uploads(records: &[Record]) -> usize {
    let eps = episodes(records);
    observations(records, &eps)
        .iter()
        .find(|o| o.phrases.first().is_some_and(|p| p.key == "obs.unfinished"))
        .and_then(|o| o.phrases[0].args.get("n")?.parse().ok())
        .unwrap_or(0)
}

fn end_of(r: &Record) -> chrono::DateTime<chrono::Utc> {
    r.time + chrono::Duration::microseconds(r.latency_us())
}

fn ms_between(a: chrono::DateTime<chrono::Utc>, b: chrono::DateTime<chrono::Utc>) -> f64 {
    (b - a).num_microseconds().unwrap_or(0) as f64 / 1000.0
}

/// From the first request's start to the last answer, in ms.
fn span_ms(records: &[Record]) -> f64 {
    let start = records.iter().map(|r| r.time).min();
    let end = records.iter().map(end_of).max();
    match (start, end) {
        (Some(s), Some(e)) => ms_between(s, e),
        _ => 0.0,
    }
}

fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

/// Whether waits before one attempt number are jittered: a quarter of them
/// or more are a tenth off their median.
fn jittered(waits: &[f64], mid: f64) -> bool {
    waits
        .iter()
        .filter(|w| (*w - mid).abs() > mid.max(1.0) * 0.1)
        .count()
        * 4
        >= waits.len()
}

/// What a run's name stands as in a request once it is taken out.
const PLACE: &str = "{trial}";

/// `text` without the run's own `name` where it stands as a whole word
/// (no letter or digit on either side): `etl-clean/state` is
/// `etl-{trial}/state`, and `cleaned/x` is left as it is.
pub fn unplace<'a>(text: &'a str, name: &str) -> std::borrow::Cow<'a, str> {
    if name.is_empty() || !text.contains(name) {
        return text.into();
    }
    let word = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric());
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    let mut before: Option<char> = None;
    while let Some(i) = rest.find(name) {
        let after = rest[i + name.len()..].chars().next();
        let prev = rest[..i].chars().next_back().or(before);
        out.push_str(&rest[..i]);
        if word(prev) || word(after) {
            out.push_str(name);
        } else {
            out.push_str(PLACE);
        }
        before = name.chars().next_back();
        rest = &rest[i + name.len()..];
    }
    out.push_str(rest);
    out.into()
}

/// The clean run's name: each run's place in the first run of a trial.
const CLEAN: &str = "clean";

/// `text` with both runs' names taken out where they stand as whole words:
/// the scenario's, then the clean run's. Two requests the same in both runs
/// read the same this way, whichever of the names the program put where;
/// so do some that are not ([`fits`] tells them apart).
fn unplace_both<'a>(text: &'a str, name: &str) -> std::borrow::Cow<'a, str> {
    match unplace(text, name) {
        std::borrow::Cow::Borrowed(t) => unplace(t, CLEAN),
        std::borrow::Cow::Owned(t) => unplace(&t, CLEAN).into_owned().into(),
    }
}

/// Whether `clean` (a clean run's text) is `trial` (the trial's) with some
/// of the scenario's `name`, where it stands as a whole word, in the clean
/// run's name's place: the places the program filled from `{trial}` or
/// `SONDE_TRIAL`, and no others. `etl-slowdown/clean/state` fits
/// `etl-clean/clean/state` (the second `clean` is the program's own word in
/// both runs) and does not fit `etl-clean/raw/state`.
pub fn fits(trial: &str, clean: &str, name: &str) -> bool {
    fn word(s: &[u8], i: usize, w: &[u8]) -> bool {
        s[i..].starts_with(w)
            && (i == 0 || !s[i - 1].is_ascii_alphanumeric())
            && s.get(i + w.len())
                .is_none_or(|b| !b.is_ascii_alphanumeric())
    }
    // from (i, j) on: a place may be taken wherever both names stand, or
    // the two read on alike; the places tried and failed are not tried again
    fn go(
        t: &[u8],
        c: &[u8],
        name: &[u8],
        (mut i, mut j): (usize, usize),
        failed: &mut BTreeSet<(usize, usize)>,
    ) -> bool {
        loop {
            if !name.is_empty()
                && word(t, i, name)
                && word(c, j, CLEAN.as_bytes())
                && !failed.contains(&(i, j))
            {
                if go(t, c, name, (i + name.len(), j + CLEAN.len()), failed) {
                    return true;
                }
                failed.insert((i, j));
            }
            match (t.get(i), c.get(j)) {
                (None, None) => return true,
                (Some(a), Some(b)) if a == b => (i, j) = (i + 1, j + 1),
                _ => return false,
            }
        }
    }
    go(
        trial.as_bytes(),
        clean.as_bytes(),
        name.as_bytes(),
        (0, 0),
        &mut BTreeSet::new(),
    )
}

/// What a request (or a commit family) is called, three ways: as written;
/// as written without its body's hash (what [`fits`] reads); and with both
/// runs' names taken out ([`unplace_both`]), under which the clean run's
/// are looked up.
struct Named {
    exact: String,
    bare: String,
    coarse: String,
}

/// A request's names ([`identity_of`]).
fn named_request(r: &Record, name: &str) -> Named {
    let exact = identity_of(r);
    let bare = identity(
        &r.method,
        &r.kind,
        r.bucket.as_deref(),
        r.key.as_deref(),
        r.query(),
        None,
    );
    let query: Vec<(String, String)> = r
        .query()
        .iter()
        .map(|(k, v)| (k.to_string(), unplace_both(v, name).into_owned()))
        .collect();
    // the body's hash is of what was sent: with a name in it, it is the
    // hash of what is kept, the names taken out (a body cut short when it
    // was kept is left to its hash)
    let body = r
        .rare()
        .request_body
        .as_deref()
        .filter(|_| r.key.is_none() && !r.rare().request_body_truncated)
        .map(|b| unplace_both(b, name))
        .filter(|b| matches!(b, std::borrow::Cow::Owned(_)))
        .map(|b| sonde_proxy::fault::body_hash(b.as_bytes()))
        .or_else(|| sonde_proxy::fault::kept_body_hash(r));
    let coarse = identity(
        &r.method,
        &r.kind,
        r.bucket
            .as_deref()
            .map(|b| unplace_both(b, name))
            .as_deref(),
        r.key.as_deref().map(|k| unplace_both(k, name)).as_deref(),
        &query,
        body.as_deref(),
    );
    Named {
        exact,
        bare,
        coarse,
    }
}

/// A conditional write's commit family's names ([`commit_family`]).
fn named_family(r: &Record, name: &str) -> Named {
    let exact = commit_family(r.bucket.as_deref(), r.key.as_deref());
    let coarse = commit_family(
        r.bucket
            .as_deref()
            .map(|b| unplace_both(b, name))
            .as_deref(),
        r.key.as_deref().map(|k| unplace_both(k, name)).as_deref(),
    );
    Named {
        bare: exact.clone(),
        exact,
        coarse,
    }
}

/// The clean run's names, to find the one a trial's request goes by.
struct Places<'a> {
    /// The scenario's name: the trial's place.
    name: &'a str,
    /// By the name with both runs' names out: the clean run's as written,
    /// and without a body's hash.
    by_coarse: HashMap<String, Vec<(String, String)>>,
}

impl<'a> Places<'a> {
    fn new(name: &'a str) -> Self {
        Places {
            name,
            by_coarse: HashMap::new(),
        }
    }

    fn add(&mut self, n: Named) {
        let all = self.by_coarse.entry(n.coarse).or_default();
        if !all.iter().any(|(e, _)| *e == n.exact) {
            all.push((n.exact, n.bare));
        }
    }

    /// The clean run's name for a trial's request: the same as written,
    /// else the one it fits with the scenario's name in the clean run's
    /// place. None for a request the clean run never sent.
    fn find(&self, n: &Named) -> Option<&str> {
        let all = self.by_coarse.get(&n.coarse)?;
        all.iter()
            .find(|(e, _)| *e == n.exact)
            .or_else(|| all.iter().find(|(_, b)| fits(&n.bare, b, self.name)))
            .map(|(e, _)| e.as_str())
    }
}

/// The clean run's requests of one name.
#[derive(Default)]
struct Meant {
    /// The ones the store answered: what the program means to get.
    answered: usize,
    /// Of those, the ones it did (2xx): for a write, what was made.
    done: usize,
    /// Two of them were in flight at once: several senders.
    concurrent: bool,
    /// The shortest wait between one's end and the next one's start, in ms.
    rhythm: Option<f64>,
    last_end: Option<chrono::DateTime<chrono::Utc>>,
}

/// The bytes of the object an answered download carried, first and last.
fn carried(r: &Record) -> Option<(u64, u64)> {
    if let Some(range) = response_header(r, "content-range") {
        let (span, _) = range.strip_prefix("bytes ")?.split_once('/')?;
        let (a, b) = span.split_once('-')?;
        return Some((a.trim().parse().ok()?, b.trim().parse().ok()?));
    }
    let len: u64 = response_header(r, "content-length")
        .and_then(|v| v.parse().ok())
        .or(r.response_bytes.get())?;
    (len > 0).then(|| (0, len - 1))
}

/// What became of a body cut short.
enum Cut {
    /// A later download carried from the cut on.
    Resumed,
    /// A later download carried the whole of it again.
    Reread,
    /// Later downloads carried some of what was missing, not all.
    Hole,
    /// Nothing after it carried what was missing.
    Taken,
}

/// Reads what the downloads after `cut` (answered, of the same object)
/// made of it.
fn cut_outcome(cut: &Record, later: &[&Record]) -> Cut {
    let Some((first, last)) = carried(cut) else {
        return Cut::Taken;
    };
    let sent = cut
        .response_bytes
        .get()
        .or_else(|| response_header(cut, sonde_proxy::CUT_HEADER)?.parse().ok())
        .unwrap_or(0);
    let from = first + sent;
    let mut spans: Vec<(u64, u64)> = later
        .iter()
        .filter_map(|r| carried(r))
        .filter(|(a, b)| *a <= last && *b >= from)
        .collect();
    if spans.is_empty() {
        return Cut::Taken;
    }
    spans.sort_unstable();
    let whole = spans.iter().any(|(a, b)| *a <= first && *b >= last);
    // what is missing, covered from its start on without a gap
    let mut upto = from;
    for (a, b) in spans {
        if a > upto {
            break;
        }
        upto = upto.max(b + 1);
    }
    if upto <= last {
        Cut::Hole
    } else if whole {
        Cut::Reread
    } else {
        Cut::Resumed
    }
}

/// `bucket/key` of a request, or its bucket and what it listed.
fn place_of(r: &Record) -> String {
    let b = r.bucket.as_deref().unwrap_or("");
    match &r.key {
        Some(k) => format!("{b}/{k}"),
        None => {
            let prefix = r
                .query()
                .iter()
                .find(|(k, _)| k == "prefix")
                .map_or("", |(_, v)| v.as_str());
            format!("{b}/{prefix}")
        }
    }
}

/// The lines of the program that sent `of`, with how many each, `first`'s
/// first, then the most: none where the run named no callers.
fn callers_of(first: &Record, of: &[&Record]) -> Vec<(String, usize)> {
    let mut out: Vec<(String, usize)> = Vec::new();
    let lead = sonde_proxy::callers::caller(first);
    for c in of.iter().filter_map(|r| sonde_proxy::callers::caller(r)) {
        match out.iter_mut().find(|(p, _)| *p == c) {
            Some((_, n)) => *n += 1,
            None => out.push((c, 1)),
        }
    }
    out.sort_by(|a, b| {
        (Some(&b.0) == lead.as_ref())
            .cmp(&(Some(&a.0) == lead.as_ref()))
            .then(b.1.cmp(&a.1))
    });
    out
}

pub fn where_of(r: &Record) -> Where {
    Where {
        kind: r.kind.to_string(),
        key: place_of(r),
        caller: sonde_proxy::callers::caller(r),
    }
}

/// The SDK's own setting that turns retries on ([`crate::fixes::retries_on`]).
fn retry_setting(sdk: &str) -> Option<&'static str> {
    crate::fixes::retries_on(crate::fixes::language(sdk)?)
}

/// Reads the trial: `clean` is the run without faults, `run` the one with.
pub fn judge(
    scenario: &sonde_proxy::fault::Scenario,
    clean: &[Record],
    clean_exit: i32,
    run: &[Record],
    exit: i32,
) -> Trial {
    let name = scenario.name.as_str();
    // how many times the program means to send each request, by the clean
    // run's name for it; and where each of the trial's is found among them
    let mut meant: HashMap<String, Meant> = HashMap::new();
    let mut won: HashMap<String, usize> = HashMap::new();
    let mut requests = Places::new(name);
    let mut logs = Places::new(name);
    // the bucket and key of each of the clean run's requests, by its name
    let mut clean_place: HashMap<String, (Option<&str>, Option<&str>)> = HashMap::new();
    let mut in_time: Vec<&Record> = clean.iter().collect();
    in_time.sort_by_key(|r| (r.time, r.id));
    for r in in_time {
        let n = named_request(r, name);
        let id = n.exact.clone();
        requests.add(n);
        clean_place.insert(id.clone(), (r.bucket.as_deref(), r.key.as_deref()));
        let m = meant.entry(id).or_default();
        m.answered += answered(r) as usize;
        m.done += done(r) as usize;
        if let Some(end) = m.last_end {
            let gap = ms_between(end, r.time);
            if gap < 0.0 {
                m.concurrent = true;
            } else {
                m.rhythm = Some(m.rhythm.map_or(gap, |g| g.min(gap)));
            }
        }
        m.last_end = Some(m.last_end.map_or(end_of(r), |e| e.max(end_of(r))));
        if is_write(r) && condition_of(r).is_some() && done(r) {
            let n = named_family(r, name);
            *won.entry(n.exact.clone()).or_default() += 1;
            logs.add(n);
        }
    }
    // each of the trial's requests under the clean run's name for it, or
    // its own when the clean run never sent it
    let named = |r: &Record| -> String {
        let n = named_request(r, name);
        requests.find(&n).map_or(n.exact.clone(), str::to_string)
    };
    let mut by_request: BTreeMap<String, Vec<&Record>> = BTreeMap::new();
    let mut families: BTreeMap<String, Vec<&Record>> = BTreeMap::new();
    for r in run {
        if is_write(r) && condition_of(r).is_some() {
            let n = named_family(r, name);
            let family = logs.find(&n).map_or(n.exact.clone(), str::to_string);
            families.entry(family).or_default().push(r);
        }
        by_request.entry(named(r)).or_default().push(r);
    }
    // the requests this run got more answers for than the clean run did
    let more_than_meant: BTreeSet<String> = by_request
        .iter()
        .filter(|(id, g)| {
            g.iter().filter(|r| answered(r)).count() > meant.get(*id).map_or(0, |m| m.answered)
        })
        .map(|(id, _)| id.clone())
        .collect();
    // this run's requests by their bucket and key
    type Place<'a> = (Option<&'a str>, Option<&'a str>);
    let mut of_place: HashMap<Place, Vec<&Record>> = HashMap::new();
    for r in run {
        of_place
            .entry((r.bucket.as_deref(), r.key.as_deref()))
            .or_default()
            .push(r);
    }
    // a write whose answer was lost, and whose key the program then read,
    // more than its clean run reads it: it asked the store, which had it
    let asked_after = |r: &Record| {
        of_place[&(r.bucket.as_deref(), r.key.as_deref())]
            .iter()
            .any(|x| {
                (x.time, x.id) > (r.time, r.id)
                    && !is_write(x)
                    && done(x)
                    && more_than_meant.contains(&named(x))
            })
    };
    // a write under a name made by chance (a UUID), sent again under a fresh
    // one, is no request seen before: told by its name's shape. Every one of
    // a shape the clean run made was made here too, so none was dropped
    let shape = |r: &Record| -> Option<String> {
        let key = crate::left::trial_names(r.key.as_deref()?, &[name, CLEAN]);
        (!crate::profile::id_spans(&key).is_empty())
            .then(|| format!("{} {}", r.kind, crate::profile::stable(&key)))
    };
    let shapes = |rs: &[Record]| {
        let mut n: HashMap<String, usize> = HashMap::new();
        for s in rs
            .iter()
            .filter(|r| is_write(r) && done(r))
            .filter_map(shape)
        {
            *n.entry(s).or_default() += 1;
        }
        n
    };
    let (shapes_meant, shapes_made) = (shapes(clean), shapes(run));
    let made_afresh = |r: &Record| {
        shape(r).is_some_and(|s| {
            let meant = shapes_meant.get(&s).copied().unwrap_or(0);
            meant > 0 && shapes_made.get(&s).copied().unwrap_or(0) >= meant
        })
    };
    let (mut faults, mut retried, mut not_retryable, mut read_again) = (0, 0, 0, 0);
    let (mut dropped_reads, mut dropped_writes, mut lost_writes) = (0, 0, 0);
    let mut checked = 0;
    let (mut attempts, mut wrote_twice) = (0u32, 0);
    let (mut cut, mut resumed, mut reread, mut holes, mut taken) = (0, 0, 0, 0, 0);
    // (which attempt the wait came before, the wait)
    let mut waits: Vec<(u32, f64)> = Vec::new();
    // (the wait a failure's answer asked for, the wait before its retry)
    let mut asked_waits: Vec<(u64, f64, bool)> = Vec::new();
    // each owed failure: sent again (None), or given up after this many
    // attempts in a row ([`stopped`])
    let mut outcomes: Vec<(&Record, Option<u32>)> = Vec::new();
    // retries of a write the store had made, which the store then refused
    // (its operation, how it was answered, whether an upload's completion)
    let mut refused: Vec<(String, String, bool)> = Vec::new();
    // the first request of each kind the verdict may turn on
    let mut at_write: Option<&Record> = None;
    let mut at_cut: Option<&Record> = None;
    let mut at_read: Option<&Record> = None;
    // every read given up, and every write never sent again: the lines
    // that sent them are named with the first's
    let mut reads_given_up: Vec<&Record> = Vec::new();
    let mut writes_given_up: Vec<&Record> = Vec::new();
    fn keep<'a>(slot: &mut Option<&'a Record>, r: &'a Record) {
        if slot.is_none_or(|s| (r.time, r.id) < (s.time, s.id)) {
            *slot = Some(r);
        }
    }
    for (id, group) in by_request.iter_mut() {
        group.sort_by_key(|r| (r.time, r.id));
        let m = meant.get(id);
        let want = m.map_or(0, |m| m.answered);
        // several senders had this request in flight at once, here or in
        // the clean run: whose attempt follows whose cannot be seen
        let concurrent =
            m.is_some_and(|m| m.concurrent) || group.windows(2).any(|w| w[1].time < end_of(w[0]));
        // the wait from a failure to the attempt after it, within a sender
        let mut wait = |streak: u32, r: &Record, next: &Record| {
            let same_place = match (
                sonde_proxy::callers::caller(r),
                sonde_proxy::callers::caller(next),
            ) {
                (Some(a), Some(b)) => a == b,
                _ => true,
            };
            if !concurrent && same_place {
                let waited = ms_between(end_of(r), next.time).max(0.0);
                waits.push((streak, waited));
                // (the program's next call is no SDK's retry: how soon it
                // came is not the SDK's wait)
                if let Some((ms, amz)) = asked_wait(r) {
                    let retry = next_attempt(r, next) != Some(false);
                    asked_waits.push((ms, waited, retry && honours_retry_after(r, amz)));
                }
            }
        };

        // bodies cut short: made good by what later downloads carried
        let cuts: Vec<usize> = (0..group.len()).filter(|&i| cut_body(group[i])).collect();
        let complete = group.iter().filter(|r| done(r)).count();
        for &i in &cuts {
            let r = group[i];
            faults += 1;
            cut += 1;
            let later: Vec<&Record> = group[i + 1..].iter().copied().filter(|r| done(r)).collect();
            // a key the clean run reads twice was read twice here too, or
            // the second read is not the first one's
            let outcome = match cut_outcome(r, &later) {
                Cut::Resumed | Cut::Reread if complete < want => Cut::Taken,
                o => o,
            };
            match outcome {
                Cut::Resumed | Cut::Reread => {
                    if matches!(outcome, Cut::Resumed) {
                        resumed += 1;
                    } else {
                        reread += 1;
                    }
                    retried += 1;
                    attempts = attempts.max(2);
                    if let Some(next) = group.get(i + 1) {
                        wait(1, r, next);
                    }
                }
                Cut::Hole => {
                    holes += 1;
                    keep(&mut at_cut, r);
                }
                Cut::Taken => {
                    taken += 1;
                    attempts = attempts.max(1);
                    keep(&mut at_cut, r);
                }
            }
        }

        let failed: Vec<usize> = (0..group.len())
            .filter(|&i| {
                let r = group[i];
                faulted(r) && !cut_body(r) && !lost_race(r) && hidden(r).is_empty()
            })
            .collect();
        if failed.is_empty() {
            continue;
        }
        faults += failed.len();
        let owed: Vec<usize> = failed
            .iter()
            .copied()
            .filter(|&i| retry_owed(group[i]))
            .collect();
        not_retryable += failed.len() - owed.len();
        if owed.is_empty() {
            continue;
        }
        // what the clean run itself never got an answer for is not owed:
        // the store fails it with no fault of sonde's
        if m.is_some() && want == 0 {
            not_retryable += owed.len();
            continue;
        }
        let read = !is_write(group[owed[0]]);
        let after_last = |i: usize| group[i + 1..].iter().any(|r| answered(r));
        // a failure followed by the next attempt of its call was sent
        // again, answered or not; unnumbered, by any attempt after it, of
        // a read the program means to make once
        let sent_again = |i: usize| {
            group
                .get(i + 1)
                .is_some_and(|next| next_attempt(group[i], next).unwrap_or(want <= 1))
        };
        // a failed write is made good by a write the store made after it, or
        // (its own answer lost, the store having made it) by any answer: an
        // error that follows, the policy's refusal or the store's own, makes
        // nothing good
        let made_after = |i: usize| {
            group[i + 1..]
                .iter()
                .any(|r| done(r) || (answered(r) && lost_answer(group[i])))
        };
        let unretried = if read {
            // a read is made good by an answer after it, however many the
            // clean run got: a loop that polls for a fixed time gets fewer
            // when backoff uses the time
            owed.iter()
                .filter(|&&i| !after_last(i) && !sent_again(i))
                .count()
        } else {
            // the program is short of this many answers: that many failures
            // were never made good, and a program gives up on the last ones
            let short = match want {
                // a request the clean run never sent (a key named by the
                // clock) is meant once, and only an answer after its failure
                // makes it good
                0 => 1usize.saturating_sub(made_after(owed[0]) as usize),
                // answers, and of them the writes made (in the store, were
                // its answer lost): a write that succeeded before the
                // failure and an error after it are two answers and one
                // write, where the clean run made two
                want => {
                    let made = group
                        .iter()
                        .filter(|r| done(r) || (faulted(r) && lost_answer(r)))
                        .count();
                    want.saturating_sub(group.iter().filter(|r| answered(r)).count())
                        .max(m.map_or(0, |m| m.done).saturating_sub(made))
                }
            };
            // a failure nothing followed was not sent again, whatever the count
            let last = (owed.last() == Some(&(group.len() - 1))) as usize;
            owed.len().min(short.max(last))
        };
        // a read the program means to make more than once, whose call the
        // SDK gave up on (its next request another call, numbered so) and
        // which the program got fewer answers of than its clean run: the
        // answers after it were its other calls', not this one's (40.0:
        // three lists, the first raised, said "survived"); the last such
        // calls, as many as the answers it is short of. Only when the
        // program made as many calls as its clean run: one making fewer
        // ran out of time, as a loop that polls for a fixed time does when
        // backoff uses it, and gave nothing up
        let ended: Vec<usize> = if read && want > 1 && calls(group) >= want {
            owed.iter()
                .copied()
                .filter(|&i| {
                    // numbered, and no later request is the SDK's next
                    // attempt at its call: calls made at once interleave,
                    // so the next request may be another's while this
                    // one's own retry comes after it
                    after_last(i)
                        && group
                            .get(i + 1)
                            .is_some_and(|next| next_attempt(group[i], next).is_some())
                        && !group[i + 1..]
                            .iter()
                            .any(|r| next_attempt(group[i], r) == Some(true))
                })
                .collect()
        } else {
            Vec::new()
        };
        let short = want
            .saturating_sub(group.iter().filter(|r| answered(r)).count())
            .min(ended.len());
        let ended = &ended[ended.len() - short..];
        let unretried = unretried + if read { short } else { 0 };
        let made_good = owed.len() - unretried;
        // a write's last failures are the ones not made good; a read's are
        // those of a call nothing followed (three lists given up are three
        // reads, each after its attempts), or one ended short of answers
        let gave_up = |n: usize, i: usize| {
            if read {
                (!after_last(i) && !sent_again(i)) || ended.contains(&i)
            } else {
                n >= made_good
            }
        };
        let mut streak = 0u32;
        for (n, &i) in owed.iter().enumerate() {
            let r = group[i];
            // failures in a row, of one call where the SDK numbered them
            streak =
                if i > 0 && faulted(group[i - 1]) && next_attempt(group[i - 1], r) != Some(false) {
                    streak + 1
                } else {
                    1
                };
            if gave_up(n, i) {
                attempts = attempts.max(streak);
                if read {
                    dropped_reads += 1;
                    outcomes.push((r, Some(streak)));
                    keep(&mut at_read, r);
                    reads_given_up.push(r);
                } else if lost_answer(r) && asked_after(r) {
                    // not sent again: looked for, and found
                    checked += 1;
                } else if want == 0 && made_afresh(r) {
                    retried += 1;
                    attempts = attempts.max(streak + 1);
                    // (made, its answer lost, and made again beside it)
                    wrote_twice += (lost_answer(r) && r.method != "DELETE") as usize;
                    if streak == 1 {
                        outcomes.push((r, None));
                    }
                } else {
                    dropped_writes += 1;
                    lost_writes += lost_answer(r) as usize;
                    outcomes.push((r, Some(streak)));
                    keep(&mut at_write, r);
                    writes_given_up.push(r);
                }
                continue;
            }
            let next = group[i + 1];
            attempts = attempts.max(streak + 1);
            let waited = ms_between(end_of(r), next.time).max(0.0);
            // a key the clean run reads again and again: what follows a
            // failed read is a retry when it comes sooner than the program
            // ever asks by itself, and otherwise not told from its next round
            let polled = read
                && want > 1
                && !faulted(next)
                && next_attempt(r, next) != Some(true)
                && m.and_then(|m| m.rhythm).is_none_or(|g| waited >= g / 2.0);
            if polled {
                read_again += 1;
                continue;
            }
            retried += 1;
            // (a failure sent again counts once, not once an attempt)
            if streak == 1 {
                outcomes.push((r, None));
            }
            wait(streak, r, next);
            if lost_answer(r) && is_write(r) && answered(next) {
                if next.is_error() {
                    // the store had done it: the second attempt found it done
                    refused.push((
                        next.kind.to_string(),
                        format!(
                            "{}{}",
                            next.status.unwrap_or(0),
                            code_of(next).map(|c| format!(" {c}")).unwrap_or_default()
                        ),
                        next.kind == "CompleteMultipartUpload",
                    ));
                } else if r.method != "DELETE"
                    && r.kind != "DeleteObjects"
                    && condition_of(r) != Some(Condition::Create)
                {
                    wrote_twice += 1;
                }
            }
        }
    }

    // races lost: by commit, not by key. The clean run says how many
    // commits the program means to make in each log.
    let (mut races, mut unrun, mut overwrote, mut blind, mut read_back) = (0, 0, 0, 0, 0);
    let (mut yielded, mut doubled) = (0, 0);
    let mut fenced = false;
    let mut at_race: Option<&Record> = None;
    let mut in_time: Vec<&Record> = run.iter().collect();
    in_time.sort_by_key(|r| (r.time, r.id));
    // the contested key written over without a condition: the other
    // writer's commit, had there been one, is gone
    let written_over = |r: &Record| {
        in_time.iter().any(|w| {
            (w.time, w.id) > (r.time, r.id)
                && is_write(w)
                && w.method != "DELETE"
                && condition_of(w).is_none()
                && done(w)
                && w.bucket == r.bucket
                && w.key == r.key
                && !w
                    .query()
                    .iter()
                    .any(|(k, _)| k == "uploadId" || k == "uploads")
        })
    };
    for (family, group) in families.iter_mut() {
        group.sort_by_key(|r| (r.time, r.id));
        let all: Vec<usize> = (0..group.len()).filter(|&i| lost_race(group[i])).collect();
        if all.is_empty() {
            continue;
        }
        faults += all.len();
        races += all.len();
        // a create of a key that is no table's log (a marker, a lock): a
        // 412 says "it is there". Taking it so is what such a writer does
        // against a real one, and so is creating it again; nothing is owed
        let (yields, lost): (Vec<usize>, Vec<usize>) = all.into_iter().partition(|&i| {
            let r = group[i];
            condition_of(r) == Some(Condition::Create)
                && !sonde_proxy::fault::is_log(r.key.as_deref())
        });
        for &i in &yields {
            if written_over(group[i]) {
                overwrote += 1;
                keep(&mut at_race, group[i]);
            } else if group[i + 1..].iter().any(|r| done(r)) {
                retried += 1;
                attempts = attempts.max(2);
            } else {
                yielded += 1;
            }
        }
        if lost.is_empty() {
            continue;
        }
        let made = group.iter().filter(|r| done(r)).count();
        let after_first = group[lost[0] + 1..].iter().filter(|r| done(r)).count();
        // more commits in the log than the clean run makes there, a write
        // answered 412 that the store holds among them: the program took
        // its own commit for the one that won and committed again over it
        let stored = made + lost.iter().filter(|&&i| lost_answer(group[i])).count();
        let want = won.get(family).copied().unwrap_or(0);
        if want > 0 && stored > want {
            doubled += stored - want;
            keep(&mut at_race, group[lost[0]]);
        }
        let short = match won.get(family).copied().unwrap_or(0) {
            0 => 1usize.saturating_sub(after_first),
            want => want.saturating_sub(made),
        };
        let unretried = lost.len().min(short);
        // run again: a commit made after it (a writer that steps on to the
        // next number, each held and answered 412 in its turn, ran none)
        let followed = lost
            .iter()
            .filter(|&&i| group[i + 1..].iter().any(|r| done(r)))
            .count();
        let made_good = (lost.len() - unretried).min(followed);
        retried += made_good;
        // every commit but the lost ones was made: with them in the store,
        // it holds as many as the clean run's
        let rest_made = short <= lost.len();
        for (n, &i) in lost.iter().enumerate() {
            let r = group[i];
            let over = written_over(r);
            if over {
                overwrote += 1;
                keep(&mut at_race, r);
            }
            if n >= made_good {
                attempts = attempts.max(1);
                // SlateDB fences a writer that loses: to stop there, having
                // written nothing more, is what the format asks of it
                let slate = r
                    .key
                    .as_deref()
                    .and_then(sonde_proxy::part::part_of)
                    .is_some_and(|p| p.format() == sonde_proxy::part::Format::SlateDB);
                let wrote_on = in_time
                    .iter()
                    .any(|w| (w.time, w.id) > (r.time, r.id) && is_write(w) && !faulted(w));
                // the write is in the store (sonde let it through) and the
                // program read the key after its 412: it may have known its
                // own write there, and been right to stop
                let looked = lost_answer(r)
                    && in_time.iter().any(|w| {
                        (w.time, w.id) > (r.time, r.id)
                            && !is_write(w)
                            && done(w)
                            && w.bucket == r.bucket
                            && w.key == r.key
                    });
                if slate && exit != 0 && !wrote_on {
                    fenced = true;
                } else if looked && rest_made && exit == clean_exit && !over {
                    read_back += 1;
                } else {
                    unrun += 1;
                    keep(&mut at_race, r);
                }
                continue;
            }
            attempts = attempts.max(2);
            if let Some(next) = group.get(i + 1) {
                let header = |x: &Record| {
                    x.request_headers()
                        .iter()
                        .find(|h| h.name.eq_ignore_ascii_case("if-match"))
                        .map(|h| h.value.clone())
                };
                // the same ETag sent again: nothing was read in between
                // that could have told the program what it lost to
                // (a write on If-Match is answered in the store's place, so
                // a program that did read again holds the same ETag still)
                let read_between = in_time.iter().any(|w| {
                    (w.time, w.id) > (r.time, r.id)
                        && (w.time, w.id) < (next.time, next.id)
                        && !is_write(w)
                        && done(w)
                        && w.bucket == r.bucket
                        && w.key == r.key
                });
                if header(r).is_some() && header(r) == header(next) && !read_between {
                    blind += 1;
                }
                if !group.windows(2).any(|w| w[1].time < end_of(w[0])) {
                    waits.push((1, ms_between(end_of(r), next.time).max(0.0)));
                }
            }
        }
    }
    // What each run leaves in the store ([`crate::left`]): each key followed
    // to its last change, read without the run's own name and without what
    // changes from run to run.
    let names = [name, CLEAN];
    // after a lost race, objects more than the clean run leaves, commits
    // apart (a commit made twice is `doubled`): what the lost commit wrote
    let orphans = if races > 0 {
        let plain = |rs: &[Record]| {
            crate::left::left(
                rs.iter().filter(|r| done(r) && condition_of(r).is_none()),
                &names,
            )
        };
        plain(run).against(&plain(clean)).map_or(0, |d| d.extra)
    } else {
        0
    };
    // an output the clean run leaves that this run wrote none of, whatever
    // its requests say: a program that went on without writing it
    // (a write sonde answered 412 in the store's place is in no store by
    // sonde's doing: what the program made of it is the races' to judge)
    let absent = crate::left::left_where(run, &names, left_made)
        .against(&crate::left::left(clean, &names))
        .filter(|d| d.absent > 0);
    // (of those, the ones with another of their make in their place: a name
    // given by chance, and not known to be the same)
    let renamed = absent.as_ref().map_or(0, |d| d.renamed);
    let absent = absent
        .filter(|d| d.absent > d.renamed)
        .map(|d| (d.absent - d.renamed, d.an_absent.unwrap_or_default()));

    let mut all: Vec<f64> = waits.iter().map(|(_, w)| *w).collect();
    all.sort_by(|a, b| a.total_cmp(b));
    let backoff_ms = (!all.is_empty()).then(|| [all[0], all[all.len() / 2], all[all.len() - 1]]);
    // jitter: within one attempt number (a backoff that doubles is not
    // jittered by doubling), only with enough waits to tell, and only of
    // waits long enough to be the program's
    let mut by_attempt: BTreeMap<u32, Vec<f64>> = BTreeMap::new();
    for (n, w) in &waits {
        by_attempt.entry(*n).or_default().push(*w);
    }
    let mut told: Vec<bool> = Vec::new();
    let mut jitter_too_short = false;
    for w in by_attempt.values_mut().filter(|w| w.len() >= 4) {
        w.sort_by(|a, b| a.total_cmp(b));
        let mid = w[w.len() / 2];
        if mid < JITTER_FLOOR_MS {
            jitter_too_short = true;
        } else {
            told.push(jittered(w, mid));
        }
    }
    let jitter = (!told.is_empty()).then(|| told.iter().any(|j| *j));
    let jitter_too_short = jitter_too_short && jitter.is_none();
    let retry_mode = retry_mode_in(run);
    let stopped = stopped(&outcomes);
    let retry_after_ms = asked_waits.iter().map(|(a, _, _)| *a).max();
    // sooner than asked by more than the machine's timing, by an SDK that
    // says it waits as asked: of another, the wait is sonde's to ask, not
    // the program's defect (38.0's review)
    let retry_after_early = asked_waits
        .iter()
        .filter(|(a, w, honours)| *honours && *w < *a as f64 * 0.9)
        .count();
    // a stall: a request held before its first byte. Cut short, it was
    // given up on (its record says so, or another attempt at it began while
    // it was held) and its retry is read as any failure's; else it was
    // waited out
    let (mut held, mut waited) = (0, 0);
    let mut at_wait: Option<&Record> = None;
    let stall = sonde_proxy::fault::stall_of(scenario);
    if stall.is_some() {
        for group in by_request.values() {
            for r in group.iter().filter(|r| r.rare().injected.is_some()) {
                if given_up(r) {
                    held += 1;
                } else if !faulted(r) {
                    held += 1;
                    let cut_short = group
                        .iter()
                        .any(|x| x.id != r.id && x.time > r.time && x.time < end_of(r));
                    if !cut_short {
                        waited += 1;
                        keep(&mut at_wait, r);
                    }
                }
            }
        }
    }

    // a listing that left out keys this run wrote: what the program did
    // with each key after, against what the clean run did with it
    let (mut stale, mut relisted, mut missed, mut rewrote, mut unused) = (0, 0, 0, 0, 0);
    // … or an object that came late: read as the clean run read it, shown
    // by a later listing and not read, or listed for the one time there was
    let comes_late = (scenario.rules.iter()).any(|r| {
        use sonde_proxy::fault::Effect::{LateObject, NewFile};
        matches!(r.effect, LateObject | NewFile)
    });
    let midway = (scenario.rules.iter()).any(|r| r.effect == sonde_proxy::fault::Effect::NewFile);
    let mut passed = 0;
    let (mut shown, mut once) = (0, 0);
    let mut at_stale: Option<&Record> = None;
    let listings: Vec<&Record> = in_time
        .iter()
        .copied()
        .filter(|x| sonde_proxy::fault::LISTINGS.contains(&x.kind.as_str()) && done(x))
        .collect();
    let mut at_clean_place: HashMap<Place, Vec<&str>> = HashMap::new();
    for (id, place) in &clean_place {
        at_clean_place.entry(*place).or_default().push(id);
    }
    for l in in_time.iter().filter(|r| !hidden(r).is_empty()) {
        for key in hidden(l) {
            stale += 1;
            // listed again, past where the stale one left it out: anew, not
            // the next page of one listing, nor from a key past it
            let of = |x: &Record, name: &str| {
                let value = x.query().iter().find(|(k, _)| k == name);
                value.map_or(String::new(), |(_, v)| v.to_string())
            };
            let paged = response_header(l, reqlog::MORE_HEADER).is_some();
            let later = listings.iter().filter(|x| {
                (x.time, x.id) > (l.time, l.id)
                    && x.bucket == l.bucket
                    && key.starts_with(&of(x, "prefix"))
                    && of(x, "continuation-token").is_empty()
                    && of(x, "marker").is_empty()
                    && !(paged && !of(x, "start-after").is_empty())
            });
            let listed_later = later.clone().next().is_some();
            // (the rounds after that were to show it, each read from)
            let rounds: Vec<&&Record> = (later.clone())
                .filter(|x| of(x, "start-after").as_str() < key)
                .collect();
            let read_from = (rounds.iter().enumerate())
                .filter(|(i, x)| {
                    let until = rounds.get(i + 1).map(|n| (n.time, n.id));
                    in_time.iter().any(|g| {
                        let at = (g.time, g.id);
                        g.kind == "GetObject"
                            && g.bucket == x.bucket
                            && at > (x.time, x.id)
                            && until.is_none_or(|u| at < u)
                            && (g.key.as_deref())
                                .is_some_and(|k| k != key && k.starts_with(&of(x, "prefix")))
                    })
                })
                .count();
            let again = !rounds.is_empty();
            relisted += again as usize;
            // the requests of the key, in this run and in the clean run
            let of_key = of_place
                .get(&(l.bucket.as_deref(), Some(key)))
                .map_or(&[][..], Vec::as_slice);
            let mut ids: BTreeSet<String> = of_key.iter().map(|x| named(x)).collect();
            if comes_late && ids.is_empty() {
                // never asked for: its read's name in the clean run
                ids.insert(named(&Record {
                    method: "GET".into(),
                    kind: "GetObject".into(),
                    bucket: l.bucket.clone(),
                    key: Some(key.into()),
                    ..Default::default()
                }));
            }
            let clean_key = ids.iter().find_map(|id| clean_place.get(id)).copied();
            if let Some(place) = clean_key {
                ids.extend(at_clean_place[&place].iter().map(|id| id.to_string()));
            }
            let (mut short, mut more, mut used) = (0, 0, false);
            for id in &ids {
                let want = meant.get(id).map_or(0, |m| m.answered);
                let got = by_request
                    .get(id)
                    .map_or(0, |g| g.iter().filter(|r| answered(r)).count());
                let write = matches!(id.split(' ').next(), Some("PUT" | "POST" | "DELETE"));
                if write {
                    more += got.saturating_sub(want);
                } else {
                    short += want.saturating_sub(got);
                    used |= want > 0;
                }
            }
            // (named by chance or by the clock, the clean run's was another
            // name: one to read where this run read others of its shape)
            if comes_late && !used {
                let shape = crate::profile::stable(key);
                let like = (in_time.iter())
                    .filter(|x| x.kind == "GetObject" && done(x) && x.bucket == l.bucket)
                    .filter(|x| {
                        (x.key.as_deref())
                            .is_some_and(|k| k != key && crate::profile::stable(k) == shape)
                    })
                    .take(2)
                    .count();
                if like > 1 {
                    used = true;
                    short = usize::from(!of_key.iter().any(|x| !is_write(x) && answered(x)));
                }
            }
            if comes_late {
                if !used {
                    unused += 1;
                } else if short == 0 {
                    // it was read
                } else if !listed_later {
                    once += 1;
                } else {
                    let at = match again {
                        true if midway && read_from > 1 => &mut passed,
                        true => &mut shown,
                        false => &mut missed,
                    };
                    *at += 1;
                    keep(&mut at_stale, l);
                }
            } else if short > 0 {
                missed += 1;
                keep(&mut at_stale, l);
            } else if more > 0 {
                rewrote += 1;
                keep(&mut at_stale, l);
            } else if !used && !again {
                unused += 1;
            }
        }
    }

    // an object another stored again before this request went on: gone by
    // with no condition, or refused by one and then looked at again
    let of_other = scenario.name == "other-writer"
        || (scenario.rules.iter()).any(|r| r.effect == sonde_proxy::fault::Effect::OtherWriter);
    let (mut others, mut looked_again) = (0, 0);
    let (mut over, mut gone, mut pieces, mut given_over) = (0, 0, 0, 0);
    // (refused, never looked at again, and the program ended by it)
    let mut turned_back = 0;
    let mut at_other: Option<&Record> = None;
    let stored_again = |r: &&&Record| {
        (r.request_headers().iter()).any(|h| {
            h.name
                .eq_ignore_ascii_case(sonde_proxy::fault::OTHER_HEADER)
        })
    };
    for r in in_time.iter().filter(stored_again).filter(|_| of_other) {
        others += 1;
        if done(r) {
            // (with a condition that held after all: on another thing)
            if condition_of(r).is_some() {
                continue;
            }
            *match r.kind.as_str() {
                "GetObject" => &mut pieces,
                "DeleteObject" => &mut gone,
                _ => &mut over,
            } += 1;
            keep(&mut at_other, r);
        } else if r.status == Some(412) {
            let again = of_place[&(r.bucket.as_deref(), r.key.as_deref())]
                .iter()
                .any(|x| (x.time, x.id) > (r.time, r.id) && !is_write(x) && done(x));
            if again {
                looked_again += 1;
            } else if exit == clean_exit && is_write(r) {
                given_over += 1;
                keep(&mut at_other, r);
            } else if exit != clean_exit {
                turned_back += 1;
                keep(&mut at_other, r);
            }
        }
    }

    // an upload whose completion the store made, its answer lost, started
    // again from its first part
    let reuploaded = run
        .iter()
        .filter(|r| r.kind == "CompleteMultipartUpload" && faulted(r) && lost_answer(r))
        .filter(|r| {
            run.iter().any(|x| {
                x.kind == "CreateMultipartUpload"
                    && (x.time, x.id) > (r.time, r.id)
                    && x.bucket == r.bucket
                    && x.key == r.key
            })
        })
        .count();

    let left_uploads = unfinished_uploads(run).saturating_sub(unfinished_uploads(clean));
    let delayed = run
        .iter()
        .filter(|r| r.rare().injected.is_some() && !faulted(r))
        .count();

    // why it is not "survived": each reason a sentence of phrases
    let mut why: Vec<Vec<Said>> = Vec::new();
    let n_of = |n: usize| {
        vec![
            ("n", n.to_string()),
            ("s", plural(n).to_string()),
            ("it", if n == 1 { "it" } else { "them" }.to_string()),
        ]
    };
    let said = |key: &str, n: usize| vec![Said::new(key, &n_of(n))];
    let mut standing = Standing::Survived;
    let any = others > 0 || run.iter().any(|r| r.rare().injected.is_some());
    if !any {
        standing = Standing::Untested;
        why.push(vec![Said::new("trial.why.notMet", &[])]);
    }
    if left_uploads > 0 {
        standing.raise(Standing::Degraded);
        why.push(said("trial.why.uploads", left_uploads));
    }
    if dropped_reads > 0 {
        standing.raise(Standing::Degraded);
        why.push(said("trial.why.reads", dropped_reads));
    }
    if orphans > 0 {
        standing.raise(Standing::Degraded);
        why.push(said("trial.why.orphans", orphans));
    }
    if blind > 0 {
        standing.raise(Standing::Degraded);
        why.push(said("trial.why.blind", blind));
    }
    if waited > 0 {
        standing.raise(Standing::Degraded);
        let mut args = n_of(waited);
        args.push(("time", ms_text(stall.unwrap_or(0) as f64)));
        why.push(vec![Said::new("trial.why.waited", &args)]);
    }
    if reuploaded > 0 {
        standing.raise(Standing::Degraded);
        let mut args = n_of(reuploaded);
        args.push((
            "its",
            if reuploaded == 1 { "its" } else { "their" }.to_string(),
        ));
        why.push(vec![Said::new("trial.why.reuploaded", &args)]);
    }
    if rewrote > 0 {
        standing.raise(Standing::Degraded);
        why.push(said("trial.why.rewrote", rewrote));
    }
    let plain = dropped_writes - lost_writes;
    if lost_writes > 0 {
        standing.raise(Standing::Degraded);
        why.push(said("trial.why.lost", lost_writes));
    }
    if plain > 0 {
        standing.raise(Standing::Degraded);
        why.push(said("trial.why.writes", plain));
    }
    if dropped_writes > 0 && exit == 0 {
        // told of a failed write, it said all was well
        standing.raise(Standing::Broke);
        if let Some(last) = why.last_mut() {
            last.push(Said::new("trial.why.exit0", &[]));
        }
    }
    if taken > 0 {
        // half a body and no read of the rest: with the clean run's exit,
        // the half was taken for the whole
        let mut reason = said("trial.why.taken", taken);
        if exit == clean_exit {
            standing.raise(Standing::Broke);
            reason.push(Said::new(
                "trial.why.taken.whole",
                &[("exit", exit.to_string())],
            ));
        } else {
            standing.raise(Standing::Degraded);
        }
        why.push(reason);
    }
    if holes > 0 {
        standing.raise(Standing::Broke);
        why.push(said("trial.why.holes", holes));
    }
    if missed > 0 {
        // it went on without what it wrote: whatever its exit says
        standing.raise(Standing::Broke);
        let mut args = n_of(missed);
        args.push(("was", if missed == 1 { "was" } else { "were" }.to_string()));
        why.push(vec![match comes_late {
            true => Said::new("trial.why.late", &args),
            false => Said::new("trial.why.missed", &args),
        }]);
    }
    if passed > 0 {
        standing.raise(Standing::Broke);
        why.push(said("trial.why.passed", passed));
    }
    for (key, n) in [
        ("trial.why.otherOver", over),
        ("trial.why.otherGone", gone),
        ("trial.why.otherPieces", pieces),
        ("trial.why.otherGiven", given_over),
    ] {
        if n > 0 {
            // with one writer it is never so: tried only by name
            standing.raise(Standing::Broke);
            why.push(said(key, n));
        }
    }
    if shown > 0 {
        // the next run may read it: this one does not say
        standing.raise(Standing::Unclear);
        why.push(said("trial.why.lateShown", shown));
    }
    if comes_late && once > 0 && once + unused == stale && standing == Standing::Survived {
        // a program that lists once does its work at one moment: an object
        // that comes after it is the next run's
        standing = Standing::Untested;
        why.push(said("trial.why.lateOnce", once));
    }
    if unrun > 0 {
        let mut args = n_of(unrun);
        args.push(("its", if unrun == 1 { "its" } else { "their" }.to_string()));
        let mut reason = vec![Said::new("trial.why.unrun", &args)];
        if exit == clean_exit {
            standing.raise(Standing::Broke);
            reason.push(Said::new(
                "trial.why.unrun.exit",
                &[("exit", exit.to_string())],
            ));
        } else {
            standing.raise(Standing::Degraded);
        }
        why.push(reason);
    }
    if overwrote > 0 {
        standing.raise(Standing::Broke);
        why.push(said("trial.why.overwrote", overwrote));
    }
    if doubled > 0 {
        // whatever its exit says: the table holds its rows twice
        standing.raise(Standing::Broke);
        why.push(said("trial.why.doubled", doubled));
    }
    // (what an object the next run would find leaves unmade: that run's too)
    if let Some((n, key)) = &absent
        && !matches!(standing, Standing::Broke | Standing::Untested)
        && exit == clean_exit
    {
        // said only where nothing else did: an exit unlike the clean run's,
        // or a write dropped, already says why
        standing.raise(Standing::Broke);
        let mut args = n_of(*n);
        args.push(("was", if *n == 1 { "was" } else { "were" }.to_string()));
        args.push(("key", key.clone()));
        why.push(vec![Said::new("trial.why.absent", &args)]);
    } else if renamed > 0 && standing == Standing::Survived && exit == clean_exit {
        standing.raise(Standing::Unclear);
        why.push(said("trial.why.renamed", renamed));
    }
    if stale > 0 && unused == stale && faults == 0 && standing == Standing::Survived {
        // a listing nothing after it turned on: no reading of it to judge
        standing = Standing::Untested;
        why.push(match comes_late {
            true => said("trial.why.lateUnused", stale),
            false => said("trial.why.staleUnused", stale),
        });
    }
    if clean_exit != 0 && standing == Standing::Survived {
        // a program that fails without faults says nothing by its exit
        standing.raise(Standing::Degraded);
        why.push(vec![Said::new(
            "trial.why.cleanExit",
            &[("exit", clean_exit.to_string())],
        )]);
    }
    if exit != clean_exit && !fenced {
        standing.raise(Standing::Broke);
        why.push(vec![Said::new(
            "trial.why.exit",
            &[
                ("exit", exit.to_string()),
                ("clean", clean_exit.to_string()),
            ],
        )]);
        // and why, where the requests say
        refused.sort();
        refused.dedup();
        why.extend(refused.into_iter().map(|(op, answer, completed)| {
            vec![Said::new(
                if completed {
                    "trial.why.refused.completed"
                } else {
                    "trial.why.refused.made"
                },
                &[("op", op), ("answer", answer)],
            )]
        }));
    }
    // an object came late and the program said it is not all there, by
    // its exit: what else it left undone is that it stopped, and nothing
    // was passed over (47.0)
    if comes_late && stale > 0 && clean_exit == 0 && exit != 0 {
        standing = Standing::Degraded;
        why = vec![vec![Said::new(
            "trial.why.lateStopped",
            &[("exit", exit.to_string())],
        )]];
    }
    // told by its condition that another had written, it stopped, and wrote
    // nothing wrong (49.0)
    if turned_back > 0 && clean_exit == 0 && exit != 0 && over + gone + pieces + given_over == 0 {
        standing = Standing::Degraded;
        why = vec![vec![Said::new(
            "trial.why.otherStopped",
            &[("exit", exit.to_string())],
        )]];
    }
    // the recording policy refused what the clean run did not ask for: the
    // policy's doing, not the fault's, whatever followed
    let by_policy = |rs: &[Record]| {
        rs.iter()
            .filter(|r| sonde_proxy::refused_by_policy(r))
            .count()
    };
    let blocked = by_policy(run).saturating_sub(by_policy(clean));
    let first_blocked = run.iter().find(|r| sonde_proxy::refused_by_policy(r));
    if blocked > 0
        && matches!(
            standing,
            Standing::Broke | Standing::Degraded | Standing::Untested | Standing::Unclear
        )
    {
        standing = Standing::Refused;
        let policy = first_blocked
            .and_then(|r| response_header(r, "x-sonde-policy"))
            .unwrap_or("no-delete")
            .to_string();
        let mut args = n_of(blocked);
        args.push(("policy", policy));
        why.insert(0, vec![Said::new("trial.why.policy", &args)]);
    }
    // where: the request the verdict turns on, and what to change there
    let last_failed = || {
        in_time
            .iter()
            .rev()
            .find(|r| faulted(r) || r.is_error() || r.rare().transport_error.is_some())
            .copied()
    };
    // the request of the first reason that names one, in the reasons'
    // order: "gave up on 7 failed reads" is at a read, not at the write
    // before it
    let at_reason = |key: &str| match key {
        "trial.why.reads" => at_read,
        "trial.why.waited" => at_wait,
        "trial.why.rewrote"
        | "trial.why.missed"
        | "trial.why.late"
        | "trial.why.lateShown"
        | "trial.why.passed" => at_stale,
        "trial.why.lost" | "trial.why.writes" => at_write,
        "trial.why.absent" | "trial.why.renamed" => at_write.or(at_read),
        "trial.why.taken" | "trial.why.holes" => at_cut,
        "trial.why.orphans"
        | "trial.why.blind"
        | "trial.why.unrun"
        | "trial.why.overwrote"
        | "trial.why.doubled" => at_race,
        k if k.starts_with("trial.why.other") => at_other,
        _ => None,
    };
    let first_reason = why
        .iter()
        .find_map(|r| r.first().and_then(|s| at_reason(&s.key)));
    let turned_on = match standing {
        Standing::Survived | Standing::Untested => None,
        Standing::Refused => first_blocked,
        _ => first_reason
            .or(at_write)
            .or(at_cut)
            .or(at_race)
            .or(at_stale)
            .or(at_other)
            .or(at_read)
            .or(at_wait)
            .or_else(|| (exit != clean_exit).then(last_failed).flatten()),
    };
    // (a request that was sent again, or owed no retry, has no advice:
    // the exit is all that is known of it)
    let given_up = |r: &Record| {
        [
            at_write, at_cut, at_race, at_stale, at_read, at_wait, at_other,
        ]
        .iter()
        .flatten()
        .any(|x| x.id == r.id)
    };
    let advice = if standing == Standing::Refused {
        // a key with the run's name in it has its place already
        let placed = first_blocked.is_some_and(|r| {
            let at = format!(
                "{}/{}",
                r.bucket.as_deref().unwrap_or_default(),
                r.key.as_deref().unwrap_or_default()
            );
            unplace(&at, &scenario.name).contains(PLACE)
        });
        Some(Said::new(
            if placed {
                "trial.advice.policy.placed"
            } else {
                "trial.advice.policy"
            },
            &[],
        ))
    } else {
        turned_on.filter(|r| given_up(r)).map(|r| {
            let sdk = sonde_proxy::callers::sdk(r);
            if cut_body(r) {
                Said::new("trial.advice.cut", &[])
            } else if lost_race(r) {
                Said::new("trial.advice.race", &[])
            } else if at_other.is_some_and(|o| o.id == r.id) {
                Said::new("trial.advice.other", &[])
            } else if !hidden(r).is_empty() {
                match comes_late {
                    true => Said::new("trial.advice.late", &[]),
                    false => Said::new("trial.advice.list", &[]),
                }
            } else if at_wait.is_some_and(|w| w.id == r.id) {
                Said::new("trial.advice.timeout", &[])
            } else if code_of(r) == Some("RequestTimeTooSkewed") {
                Said::new("trial.advice.skew", &[])
            } else {
                match stopped {
                    Some((RetriesStopped::Quota, [n, m])) => {
                        return Said::new(
                            "trial.advice.quota",
                            &[("n", n.to_string()), ("m", m.to_string())],
                        );
                    }
                    Some((RetriesStopped::Attempts, [n, _])) => {
                        // more attempts than it made, by the SDK's own
                        // setting, in standard mode (in legacy mode 5 are
                        // botocore's default: 5 is no more)
                        let more = (2 * n as u32).max(5);
                        let setting = sdk.as_deref().and_then(|s| {
                            Some((
                                s,
                                crate::fixes::more_attempts(crate::fixes::language(s)?, more)?,
                            ))
                        });
                        if let Some((sdk, setting)) = setting {
                            return Said::new(
                                "trial.advice.attempts",
                                &[
                                    ("sdk", sdk.to_string()),
                                    ("n", n.to_string()),
                                    ("more", more.to_string()),
                                    ("setting", setting),
                                ],
                            );
                        }
                    }
                    _ => {}
                }
                match sdk.as_deref().and_then(|s| Some((s, retry_setting(s)?))) {
                    Some((sdk, setting)) => Said::new(
                        "trial.advice.retries",
                        &[("sdk", sdk.to_string()), ("setting", setting.to_string())],
                    ),
                    None => Said::new("trial.advice.retry", &[]),
                }
            }
        })
    };
    Trial {
        scenario: scenario.name.clone(),
        about: scenario.about.clone(),
        times: sonde_proxy::fault::pressed(scenario),
        standing,
        exit,
        clean_exit,
        faults,
        retried,
        not_retryable: not_retryable + yielded,
        read_again,
        dropped_reads: dropped_reads + taken + holes,
        dropped_writes: dropped_writes + unrun,
        lost_writes,
        checked,
        reuploaded,
        held,
        waited,
        stale: if comes_late { 0 } else { stale },
        late: if comes_late { stale } else { 0 },
        relisted,
        missed,
        others,
        unasked: over + gone + pieces,
        looked_again,
        rewrote,
        cut,
        resumed,
        reread,
        races,
        read_back,
        yielded,
        fenced,
        attempts,
        backoff_ms,
        jitter,
        jitter_too_short,
        retry_mode,
        retries_stopped: stopped.map(|(s, _)| s),
        retry_after_ms,
        retry_after_early,
        requests: run.len(),
        clean_requests: clean.len(),
        delayed,
        wall_ms: span_ms(run),
        clean_wall_ms: span_ms(clean),
        left_uploads,
        wrote_twice,
        data: None,
        finding: (!why.is_empty()).then(|| TrialFinding {
            why,
            at: turned_on.map(where_of),
            sdk: turned_on.and_then(sonde_proxy::callers::sdk),
            advice,
            callers: turned_on
                .map(|r| {
                    let like = |x: Option<&Record>| x.is_some_and(|x| x.id == r.id);
                    let of: &[&Record] = if like(at_read) {
                        &reads_given_up
                    } else if like(at_write) {
                        &writes_given_up
                    } else {
                        std::slice::from_ref(&r)
                    };
                    callers_of(r, of)
                })
                .unwrap_or_default(),
        }),
        run: None,
        history: Vec::new(),
    }
}

fn stem_of(run: &std::path::Path) -> String {
    let name = run
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    name.strip_suffix(".sonde").unwrap_or(&name).to_string()
}

/// The folder a run's trial runs are recorded in, beside its run.
pub fn folder_for(run: &std::path::Path) -> std::path::PathBuf {
    run.with_file_name("trials")
}

/// The stem a trial's run file is given: `<run>.<scenario>`, and its
/// strength when pressed (`<run>.slowdown-3x`): two strengths, two files.
pub fn run_stem(run: &std::path::Path, scenario: &sonde_proxy::fault::Scenario) -> String {
    match sonde_proxy::fault::pressed(scenario) {
        Some(n) => format!("{}.{}-{n}x", stem_of(run), scenario.name),
        None => format!("{}.{}", stem_of(run), scenario.name),
    }
}

/// Whether a file in a run's `trials/` folder is one of that run's trial
/// runs: `<run>.<scenario>.sonde`, a scenario's name having no dot.
fn is_trial_of(run: &std::path::Path, name: &str) -> bool {
    name.strip_prefix(&format!("{}.", stem_of(run)))
        .and_then(|rest| rest.strip_suffix(".sonde"))
        .is_some_and(|scenario| {
            !scenario.is_empty()
                && scenario
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        })
}

/// Where a trial's run is: in its run's `trials/` folder, under the
/// name the verdict keeps. Only a name of that run's is taken: what the
/// file says (it may have come with a shared run) is never a path.
pub fn run_path(run: &std::path::Path, t: &Trial) -> Option<std::path::PathBuf> {
    let kept = t.run.as_deref()?;
    let name = kept.rsplit(['/', '\\']).next()?;
    is_trial_of(run, name).then(|| folder_for(run).join(name))
}

/// Removes what a run's trials left: its verdicts, and the files in its own
/// `trials/` folder that are named for it. Before a run is recorded again,
/// and when it is deleted. Nothing the verdicts' file names is removed.
pub fn remove(run: &std::path::Path) {
    let dir = folder_for(run);
    for f in files_of(run) {
        let _ = std::fs::remove_file(f);
    }
    crate::index::set(run, crate::index::Change::NoTrials);
    // (only when nothing else is in it)
    let _ = std::fs::remove_dir(dir);
}

/// The files a run's trials left in its own `trials/` folder, named for
/// it: what [`remove`] removes (a dry run says them).
pub fn files_of(run: &std::path::Path) -> Vec<std::path::PathBuf> {
    let dir = folder_for(run);
    let mut out: Vec<std::path::PathBuf> = std::fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        // a file of the folder itself, never one a link points to
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter(|e| is_trial_of(run, &e.file_name().to_string_lossy()))
        .map(|e| dir.join(e.file_name()))
        .collect();
    out.sort();
    out
}

/// Keeps a run's trials in its folder's index, so that the app and `sonde
/// check` read what the last trial found.
pub fn save(run: &std::path::Path, trials: &[Trial]) -> std::io::Result<()> {
    if !run
        .parent()
        .is_some_and(|d| d.as_os_str().is_empty() || d.is_dir())
    {
        return Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("no folder for {}", run.display()),
        ));
    }
    crate::index::set(run, crate::index::Change::Trials(trials.to_vec()));
    Ok(())
}

/// A run's trials; none when it was never tried.
pub fn load(run: &std::path::Path) -> Vec<Trial> {
    crate::index::get(run).trials.unwrap_or_default()
}

/// A run's trials in a word: the worst standing among them (broke, then
/// degraded, refused, unclear, told, leftovers, then survived; untested when none met a request).
pub fn worst(trials: &[Trial]) -> Option<Standing> {
    [
        Standing::Broke,
        Standing::Degraded,
        Standing::Refused,
        Standing::Unclear,
        Standing::Told,
        Standing::Leftovers,
        Standing::Survived,
        Standing::Untested,
    ]
    .into_iter()
    .find(|s| trials.iter().any(|t| t.standing == *s))
}

/// The places a command gives a run of a trial named `name` (`clean`, or
/// the scenario's): each word with `{trial}`, up to its last `{trial}` and
/// past any `=` and `scheme://` (`--out=s3://b/etl-{trial}/` is
/// `b/etl-clean`). Keys under them are that run's own ([`sonde_proxy::Made::own_place`]).
pub fn places(command: &[String], name: &str) -> Vec<String> {
    command
        .iter()
        .filter_map(|w| {
            let at = w.rfind(PLACE)?;
            let mut place = format!("{}{name}", w[..at].replace(PLACE, name));
            if let Some(eq) = place.rfind('=') {
                place = place[eq + 1..].to_string();
            }
            if let Some(scheme) = place.find("://") {
                place = place[scheme + 3..].to_string();
            }
            Some(place)
        })
        .collect()
}

/// A scenario's verdict as its program keeps it: when, how it stood, and
/// the run (its file name).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Seen {
    pub at: chrono::DateTime<chrono::Utc>,
    pub standing: Standing,
    pub run: String,
}

/// Program → scenario as asked (`slowdown:3`) → its verdicts, oldest first.
pub type Verdicts = BTreeMap<String, BTreeMap<String, Vec<Seen>>>;

/// The most verdicts kept per scenario of a program.
pub const HISTORY_KEPT: usize = 50;

/// Every program's verdicts, as the folder's index keeps them ([`crate::index`]).
pub fn read_verdicts(dir: &std::path::Path) -> Verdicts {
    crate::index::of(dir)
        .folder
        .verdicts
        .iter()
        .filter_map(|(k, v)| Some((k.clone(), serde_json::from_value(v.clone()).ok()?)))
        .collect()
}

/// Adds a trial's verdicts to its program's, in `dir`.
pub fn record(
    dir: &std::path::Path,
    program: &str,
    run: &str,
    at: chrono::DateTime<chrono::Utc>,
    trials: &[Trial],
) -> std::io::Result<()> {
    if trials.is_empty() {
        return Ok(());
    }
    crate::index::update(dir, |ix| {
        let mut mine: BTreeMap<String, Vec<Seen>> = ix
            .folder
            .verdicts
            .get(program)
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default();
        for t in trials {
            let seen = mine.entry(t.asked()).or_default();
            seen.push(Seen {
                at,
                standing: t.standing,
                run: run.to_string(),
            });
            let over = seen.len().saturating_sub(HISTORY_KEPT);
            seen.drain(..over);
        }
        let changes = serde_json::to_value(&mine)
            .map(|v| vec![(program.to_string(), crate::index::Change::Verdicts(Some(v)))])
            .unwrap_or_default();
        (changes, ())
    })
}

/// A trial of a clean run under way, as the CLI and the app run it: the
/// caller runs the command once per scenario (to [`Trying::path`]), and each
/// run is judged here against the clean one; [`Trying::finish`] keeps the
/// verdicts beside the run and with its program's.
pub struct Trying {
    file: std::path::PathBuf,
    of: String,
    program: Option<String>,
    kept: BTreeMap<String, Vec<Seen>>,
    at: chrono::DateTime<chrono::Utc>,
    trials: Vec<Trial>,
}

impl Trying {
    /// Begins a trial of the run in `file`: the last trial's verdicts and
    /// runs go, and its scenarios' runs go in its `trials/` folder (they are
    /// not runs of the program: no trend, baseline or "newest" counts them).
    pub fn begin(file: &std::path::Path, clean: &crate::run::RunHeader) -> std::io::Result<Trying> {
        remove(file);
        std::fs::create_dir_all(folder_for(file))?;
        let program = crate::program::key_of(clean);
        let kept = program
            .as_deref()
            .and_then(|p| read_verdicts(&runs_of(file)).remove(p))
            .unwrap_or_default();
        Ok(Trying {
            file: file.to_path_buf(),
            of: file
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            program,
            kept,
            at: chrono::Utc::now(),
            trials: Vec::new(),
        })
    }

    /// Where the run under `scenario` is recorded.
    pub fn path(&self, scenario: &sonde_proxy::fault::Scenario) -> std::path::PathBuf {
        crate::run::fresh_path(&folder_for(&self.file), &run_stem(&self.file, scenario))
    }

    /// The file name of the run tried.
    pub fn of(&self) -> &str {
        &self.of
    }

    /// Judges the run under `scenario` (in `file`, exited `exit`) against the
    /// clean one: with its scenario's verdicts so far, this one last.
    pub fn judge(
        &mut self,
        scenario: &sonde_proxy::fault::Scenario,
        clean: &[Record],
        clean_exit: i32,
        file: &std::path::Path,
        run: &[Record],
        exit: i32,
    ) -> &mut Trial {
        self.keep(judge(scenario, clean, clean_exit, run, exit), Some(file))
    }

    /// Takes a verdict, of the run in `file`: with its scenario's so far.
    pub fn keep(&mut self, mut t: Trial, file: Option<&std::path::Path>) -> &mut Trial {
        t.run = file
            .and_then(|f| f.file_name())
            .map(|n| n.to_string_lossy().into_owned());
        if self.program.is_some() {
            t.history = self.kept.get(&t.asked()).cloned().unwrap_or_default();
            t.history.push(Seen {
                at: self.at,
                standing: t.standing,
                run: self.of.clone(),
            });
        }
        self.trials.push(t);
        self.trials.last_mut().expect("just pushed")
    }

    /// Ends a trial cut short: a verdict on half a trial would be read as one.
    pub fn cancel(self) {
        remove(&self.file);
    }

    /// Keeps the verdicts, beside the run and with its program's (the
    /// history is the program's, not the run's: kept apart). A trial that
    /// judged nothing leaves no folder. Its trials, each with its history
    /// ([`changes`] reads it), and whether keeping them with the program's
    /// failed (said, not fatal).
    pub fn finish(self) -> std::io::Result<(Vec<Trial>, Option<std::io::Error>)> {
        if self.trials.is_empty() {
            let _ = std::fs::remove_dir(folder_for(&self.file));
            return Ok((self.trials, None));
        }
        let kept: Vec<Trial> = self
            .trials
            .iter()
            .map(|t| Trial {
                history: Vec::new(),
                ..t.clone()
            })
            .collect();
        save(&self.file, &kept)?;
        let kept = match &self.program {
            Some(p) => record(&runs_of(&self.file), p, &self.of, self.at, &self.trials).err(),
            None => None,
        };
        Ok((self.trials, kept))
    }
}

/// The folder a run is in, where its program's verdicts are kept.
fn runs_of(run: &std::path::Path) -> std::path::PathBuf {
    match run.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => std::path::PathBuf::from("."),
    }
}

/// Gives each of a run's trials its scenario's history, up to this run's
/// verdict (`run`: the run's file name): none for a run the program's
/// verdicts do not name.
pub fn with_history(dir: &std::path::Path, program: &str, run: &str, trials: &mut [Trial]) {
    let all = read_verdicts(dir);
    let Some(mine) = all.get(program) else {
        return;
    };
    for t in trials {
        if let Some(seen) = mine.get(&t.asked())
            && let Some(at) = seen.iter().rposition(|s| s.run == run)
        {
            t.history = seen[..=at].to_vec();
        }
    }
}

/// A run's trials as `check` and `show` say them: each with its
/// scenario's history for `program`, kept in the run's folder.
pub fn load_with_history(run: &std::path::Path, program: Option<&str>) -> Vec<Trial> {
    let mut trials = load(run);
    if let (Some(p), Some(name)) = (program, run.file_name()) {
        let dir = run
            .parent()
            .filter(|d| !d.as_os_str().is_empty())
            .unwrap_or(std::path::Path::new("."));
        with_history(dir, p, &name.to_string_lossy(), &mut trials);
    }
    trials
}

/// A day as the history says it: `12 Nov`, with the year when not this one's.
fn day(at: chrono::DateTime<chrono::Utc>) -> String {
    use chrono::Datelike;
    let local = at.with_timezone(&chrono::Local);
    if local.year() == sonde_fmt::clock::now().with_timezone(&chrono::Local).year() {
        local.format("%-d %b").to_string()
    } else {
        local.format("%-d %b %Y").to_string()
    }
}

impl Trial {
    /// A trial of `scenario` that found nothing yet.
    pub(crate) fn none(scenario: &sonde_proxy::fault::Scenario) -> Trial {
        judge(scenario, &[], 0, &[], 0)
    }

    /// The scenario's history in a few words, when there is one: `broke on
    /// 12 Nov, survived since`, or `survived since 10 Nov`.
    pub fn since(&self) -> Option<String> {
        let last = self.history.last()?;
        if self.history.len() < 2 {
            return None;
        }
        Some(
            match self
                .history
                .iter()
                .rposition(|s| s.standing != last.standing)
            {
                Some(i) => format!(
                    "{} on {}, {} since",
                    self.history[i].standing.label(),
                    day(self.history[i].at),
                    last.standing.label()
                ),
                None => format!(
                    "{} since {}",
                    last.standing.label(),
                    day(self.history[0].at)
                ),
            },
        )
    }

    /// The scenario as it was asked for: its name, and how hard it pressed
    /// when that was more than once (`slowdown:3`).
    pub fn asked(&self) -> String {
        match self.times {
            Some(n) => format!("{}:{n}", self.scenario),
            None => self.scenario.clone(),
        }
    }

    /// What happened, in a line: the figures behind the standing, then why
    /// it is not "survived", the request it turns on and what to change.
    pub fn line(&self) -> String {
        let mut parts: Vec<String> = self.since().into_iter().collect();
        if let Some(d) = &self.data {
            parts.push(crate::data::line(self, d));
            return parts.join(" · ");
        }
        let owed = self.faults.saturating_sub(self.not_retryable);
        if self.faults > 0 {
            let n = format!("{} fault{}", self.faults, plural(self.faults));
            let mut said = if owed == 0 {
                // a 404 is not sent again: the verdict is the exit's
                format!("{n}, none a retry is owed for")
            } else if self.retried == owed {
                format!("{n}, {}retried", if owed == 1 { "" } else { "all " })
            } else {
                format!("{n}, {} retried", self.retried)
            };
            if let Some(mode) = &self.retry_mode {
                said.push_str(&format!(" ({mode} retry mode)"));
            }
            if self.read_again > 0 {
                // a poll: the answer after a failed read may be the loop's own
                said.push_str(&format!(
                    ", {} read again later (a key the program reads repeatedly: a retry or its next round)",
                    self.read_again
                ));
            }
            parts.push(said);
        }
        if self.cut > 0 {
            let mut how = Vec::new();
            if self.resumed > 0 {
                how.push(format!("{} resumed from the cut", self.resumed));
            }
            if self.reread > 0 {
                how.push(format!("{} read again whole", self.reread));
            }
            // (cut and never made good: the reasons say it, once)
            if !how.is_empty() {
                parts.push(format!(
                    "{} bod{} cut: {}",
                    self.cut,
                    if self.cut == 1 { "y" } else { "ies" },
                    how.join(", ")
                ));
            }
        }
        if self.checked > 0 {
            parts.push(format!(
                "{} lost answer{} not sent again but read back: the store has {}",
                self.checked,
                plural(self.checked),
                if self.checked == 1 { "it" } else { "them" },
            ));
        }
        // (one waited out: the reasons say it, and the time it took)
        let cut_short = self.held - self.waited;
        if cut_short > 0 {
            parts.push(format!(
                "{} held before {} first byte: {} cut short and sent again",
                self.held,
                if self.held == 1 { "its" } else { "their" },
                if cut_short == self.held && cut_short > 1 {
                    "all".to_string()
                } else {
                    cut_short.to_string()
                },
            ));
        }
        if self.stale > 0 {
            let mut said = format!(
                "{} key{} this run wrote left out of a listing",
                self.stale,
                plural(self.stale)
            );
            if self.relisted > 0 {
                said.push_str(&format!(": {} listed again", self.relisted));
            }
            parts.push(said);
        }
        if self.late > 0 {
            let mut said = format!(
                "{} object{} came after the first listing of its place",
                self.late,
                plural(self.late)
            );
            if self.relisted > 0 {
                said.push_str(&format!(": {} listed later", self.relisted));
            }
            parts.push(said);
        }
        if self.others > 0 {
            let mut said = format!(
                "{} object{} stored again by another between a look and what went by it",
                self.others,
                plural(self.others)
            );
            if self.looked_again > 0 {
                said.push_str(&format!(
                    ": {} refused, and looked at again",
                    self.looked_again
                ));
            }
            parts.push(said);
        }
        if self.read_back > 0 {
            parts.push(format!(
                "{} lost write{} read back and not written again: the store has {} (sonde let {} through), so no commit is missing",
                self.read_back,
                plural(self.read_back),
                if self.read_back == 1 { "it" } else { "them" },
                if self.read_back == 1 { "it" } else { "them" },
            ));
        }
        if self.yielded > 0 {
            parts.push(format!(
                "{} create{} answered 412 and taken as made, as against a writer that won (none did: sonde sent no write on, and {} in no store)",
                self.yielded,
                plural(self.yielded),
                if self.yielded == 1 {
                    "the key is"
                } else {
                    "the keys are"
                },
            ));
        }
        if self.fenced {
            parts.push(format!(
                "fenced: it stopped at the 412 (exit {}) and wrote nothing after, as SlateDB means a writer to",
                self.exit
            ));
        }
        if let Some([lo, mid, hi]) = self.backoff_ms {
            // as they read: 1.02 s and 1.04 s are both "1.0 s"
            let (low, high) = (ms_text(lo), ms_text(hi));
            parts.push(if low == high {
                format!("after {}", ms_text(mid))
            } else {
                match self.jitter {
                    Some(true) => format!("after {low} to {high} (jittered)"),
                    Some(false) => format!("after {low} to {high} (in step)"),
                    None if self.jitter_too_short => {
                        format!("after {low} to {high} (too short to tell jitter)")
                    }
                    None => format!("after {low} to {high}"),
                }
            });
        }
        if let (n @ 1.., Some(asked)) = (self.retry_after_early, self.retry_after_ms) {
            parts.push(format!(
                "{n} retr{} sent sooner than the {} the store asked for",
                if n == 1 { "y" } else { "ies" },
                ms_text(asked as f64)
            ));
        }
        if self.delayed > 0 && self.faults == 0 && self.wall_ms > 0.0 {
            parts.push(format!(
                "{} delayed · took {} (the clean run {})",
                self.delayed,
                ms_text(self.wall_ms),
                ms_text(self.clean_wall_ms)
            ));
        }
        if self.clean_requests > 0 && self.requests != self.clean_requests {
            let ratio = format!("{:.1}", self.requests as f64 / self.clean_requests as f64);
            if ratio != "1.0" {
                parts.push(format!("{ratio}× the requests"));
            }
        }
        if self.wrote_twice > 0 {
            parts.push(format!("{} written twice", self.wrote_twice));
        }
        // why it is not "survived" is its finding's ([`findings`]); one that
        // is none (it met nothing, the clean run failed) is said here
        if !matches!(self.standing, Standing::Broke | Standing::Degraded) {
            parts.extend(self.reasons());
            parts.extend(self.advice().map(|a| a.en()));
        }
        parts.join(" · ")
    }

    /// Why it is not "survived", a sentence each, in English.
    pub fn reasons(&self) -> Vec<String> {
        self.finding.as_ref().map_or_else(Vec::new, |f| {
            f.why
                .iter()
                .map(|r| r.iter().map(Said::en).collect())
                .collect()
        })
    }

    /// The request the verdict turns on.
    pub fn at(&self) -> Option<Where> {
        self.finding.as_ref().and_then(|f| f.at.clone())
    }

    /// What to change, where the requests say.
    pub fn advice(&self) -> Option<Said> {
        self.finding.as_ref().and_then(|f| f.advice.clone())
    }

    /// The verdict as a command writes it (`show`, `check`): its finding is
    /// the run's ([`findings`]), not said twice.
    pub fn verdict(&self) -> Trial {
        Trial {
            finding: None,
            ..self.clone()
        }
    }

    /// Its finding's identity: `trial|slowdown:3`.
    pub fn identity(&self) -> String {
        format!("{TRIAL}|{}", self.asked())
    }
}

/// The kind a trial's finding is of.
pub const TRIAL: &str = "trial";

/// A sentence of a verdict as a run's phrase: its key and its arguments by
/// the names its English template gives them. None for a key the locale
/// does not have.
fn phrase_of(s: &Said) -> Option<crate::phrase::Phrase> {
    let (key, template) = sonde_fmt::words::phrase_entry(&s.key)?;
    let args: Vec<(&'static str, String)> = s
        .args
        .iter()
        .filter_map(|(name, v)| {
            let at = template.find(&format!("%{{{name}}}"))? + 2;
            Some((&template[at..at + name.len()], v.clone()))
        })
        .collect();
    Some(crate::phrase::p(key, &args))
}

/// What to change for a verdict's advice, in each SDK's language: the
/// advice as a comment, then the setting or the code that does it, where a
/// template says it (retries, a timeout, a body read to its end).
fn fixes_for(advice: &Said) -> Vec<crate::fixes::Fix> {
    let said = advice.en();
    let said = said.trim_end_matches('.');
    // the attempts to allow (none said: the catalogue's)
    let more = advice
        .args
        .get("more")
        .and_then(|m| m.parse().ok())
        .unwrap_or(5);
    let code = |lang: &str| -> Option<std::borrow::Cow<'static, str>> {
        use crate::fixes::ASYNCIO;
        use crate::fixes::asyncio::client as aio_client;
        use std::borrow::Cow::{Borrowed, Owned};
        Some(match (advice.key.as_str(), lang) {
            // botocore signs again by the machine's clock: no retry helps it
            ("trial.advice.skew", "python" | ASYNCIO) => return None,
            // (its client opened with the setting, the program on it)
            ("trial.advice.retries" | "trial.advice.retry", ASYNCIO) => {
                Owned(aio_client("retries={\"mode\": \"standard\"}"))
            }
            ("trial.advice.attempts", ASYNCIO) => Owned(aio_client(&format!(
                "retries={{\"mode\": \"standard\", \"total_max_attempts\": {more}}}"
            ))),
            ("trial.advice.quota", ASYNCIO) => {
                Owned(aio_client("retries={\"mode\": \"adaptive\"}"))
            }
            ("trial.advice.timeout", ASYNCIO) => Owned(aio_client(
                "connect_timeout=2, read_timeout=2, retries={\"mode\": \"standard\"}",
            )),
            ("trial.advice.cut", ASYNCIO) => Borrowed(
                "from aiohttp import ClientPayloadError\nfrom botocore.exceptions import IncompleteReadError, ResponseStreamingError\nfor attempt in range(5):\n    obj = await s3.get_object(Bucket=b, Key=k)\n    try:\n        body = await obj[\"Body\"].read()\n        break\n    except (ClientPayloadError, IncompleteReadError, ResponseStreamingError):  # cut short: read it again\n        pass\nelse:\n    raise IOError(f\"{k}: cut short 5 times\")",
            ),
            ("trial.advice.retries" | "trial.advice.retry", "python") => Owned(format!(
                "from botocore.config import Config\ns3 = {}",
                crate::fixes::retries_on("python")?
            )),
            ("trial.advice.retries" | "trial.advice.retry" | "trial.advice.skew", l) => {
                Borrowed(crate::fixes::retries_on(l)?)
            }
            ("trial.advice.attempts", "python") => Owned(format!(
                "from botocore.config import Config\ns3 = {}",
                crate::fixes::more_attempts("python", more)?
            )),
            ("trial.advice.attempts", l) => Owned(crate::fixes::more_attempts(l, more)?),
            // a quota run out: fewer calls failing at once, which adaptive
            // mode paces, or (where the SDK lets it be) no quota
            ("trial.advice.quota", "python") => Borrowed(
                "from botocore.config import Config\ns3 = boto3.client(\"s3\", config=Config(retries={\"mode\": \"adaptive\"}))",
            ),
            ("trial.advice.quota", "java") => Borrowed(
                "// or standard mode with no quota: AwsRetryStrategy.standardRetryStrategy().toBuilder().circuitBreakerEnabled(false).build()\nS3Client.builder().overrideConfiguration(o -> o.retryStrategy(AwsRetryStrategy.adaptiveRetryStrategy())).build()",
            ),
            ("trial.advice.quota", "go") => Borrowed(
                "// or standard mode with no quota: config.WithRetryer(func() aws.Retryer { return retry.NewStandard(func(o *retry.StandardOptions) { o.RateLimiter = ratelimit.None }) })\nconfig.LoadDefaultConfig(ctx, config.WithRetryMode(aws.RetryModeAdaptive))",
            ),
            ("trial.advice.quota", "js") => Borrowed("new S3Client({ retryMode: \"adaptive\" })"),
            ("trial.advice.quota", crate::fixes::RUST_AWS) => Borrowed(
                "aws_config::defaults(BehaviorVersion::latest()).retry_config(RetryConfig::adaptive()).load().await",
            ),
            // a stall is 5 s or more (sonde's slow-first-byte holds 10 s); a
            // timeout of 2 s on each read, not on a whole download
            ("trial.advice.timeout", "python") => Borrowed(
                "from botocore.config import Config\ns3 = boto3.client(\"s3\", config=Config(connect_timeout=2, read_timeout=2, retries={\"mode\": \"standard\"}))",
            ),
            ("trial.advice.timeout", "js") => Borrowed(
                "new S3Client({ retryMode: \"standard\", requestHandler: new NodeHttpHandler({ connectionTimeout: 2000, socketTimeout: 2000 }) })",
            ),
            ("trial.advice.timeout", "go") => Borrowed(
                "s3.NewFromConfig(cfg, func(o *s3.Options) {\n    o.HTTPClient = awshttp.NewBuildableClient().WithTransportOptions(func(t *http.Transport) { t.ResponseHeaderTimeout = 2 * time.Second })\n})",
            ),
            ("trial.advice.timeout", crate::fixes::RUST_AWS) => Borrowed(
                "aws_config::defaults(BehaviorVersion::latest()).timeout_config(TimeoutConfig::builder().connect_timeout(Duration::from_secs(2)).read_timeout(Duration::from_secs(2)).build()).retry_config(RetryConfig::standard()).load().await",
            ),
            ("trial.advice.timeout", "java") => Borrowed(
                "// (the artifact apache5-client, the SDK's HTTP client; on an older SDK, ApacheHttpClient of apache-client)\nS3Client.builder().httpClientBuilder(Apache5HttpClient.builder().socketTimeout(Duration.ofSeconds(2))).overrideConfiguration(o -> o.retryStrategy(RetryMode.STANDARD)).build()",
            ),
            // an error that says nothing of the object is not "not there"
            ("trial.advice.denied.read", "python" | ASYNCIO) => Owned(format!(
                "from botocore.exceptions import ClientError\ntry:\n    obj = {}s3.get_object(Bucket=b, Key=k)\nexcept ClientError as e:\n    if e.response[\"Error\"][\"Code\"] != \"NoSuchKey\":\n        raise  # refused, not \"none yet\"\n    obj = None",
                if lang == ASYNCIO { "await " } else { "" }
            )),
            ("trial.advice.denied.write", "python") => Borrowed(
                "from concurrent.futures import ThreadPoolExecutor\nwith ThreadPoolExecutor(8) as pool:\n    uploads = [pool.submit(s3.put_object, Bucket=b, Key=key, Body=data) for key, data in bodies.items()]\nfor upload in uploads:\n    upload.result()  # raises what the upload raised: before the manifest or marker is written",
            ),
            ("trial.advice.denied.write", ASYNCIO) => Borrowed(
                "import asyncio\nuploads = [s3.put_object(Bucket=b, Key=key, Body=data) for key, data in bodies.items()]\nawait asyncio.gather(*uploads)  # raises what an upload raised (not return_exceptions=True unread)",
            ),
            ("trial.advice.denied.write", "js") => Borrowed(
                "const uploads = Object.entries(bodies).map(([Key, Body]) => s3.send(new PutObjectCommand({ Bucket: b, Key, Body })));\nawait Promise.all(uploads); // rejects as the first upload does (allSettled: look at each)",
            ),
            ("trial.advice.denied.deletes", "python" | ASYNCIO) => Owned(format!(
                "out = {}s3.delete_objects(Bucket=b, Delete={{\"Objects\": [{{\"Key\": key}} for key in keys]}})\nif out.get(\"Errors\"):\n    raise RuntimeError(out[\"Errors\"])",
                if lang == ASYNCIO { "await " } else { "" }
            )),
            ("trial.advice.denied.deletes", "js") => Borrowed(
                "const out = await s3.send(new DeleteObjectsCommand({ Bucket: b, Delete: { Objects: keys.map((Key) => ({ Key })) } }));\nif (out.Errors?.length) throw new Error(JSON.stringify(out.Errors));",
            ),
            ("trial.advice.denied.deletes", "go") => Borrowed(
                "ids := make([]types.ObjectIdentifier, len(keys))\nfor i := range keys { ids[i].Key = &keys[i] }\nout, err := s3c.DeleteObjects(ctx, &s3.DeleteObjectsInput{Bucket: &b, Delete: &types.Delete{Objects: ids}})\nif err != nil { return err }\nif len(out.Errors) > 0 { return fmt.Errorf(\"%d not deleted: %s\", len(out.Errors), aws.ToString(out.Errors[0].Key)) }",
            ),
            // a body cut short is an error as it is read, never a short body
            ("trial.advice.cut", "python") => Borrowed(
                "from botocore.exceptions import IncompleteReadError, ResponseStreamingError\nobj = s3.get_object(Bucket=b, Key=k)\nstream, body = obj[\"Body\"], b\"\"\nfor attempt in range(5):\n    try:\n        for chunk in stream.iter_chunks():\n            body += chunk\n        break\n    except (IncompleteReadError, ResponseStreamingError):  # cut short: the rest, of the same object\n        stream = s3.get_object(Bucket=b, Key=k, Range=f\"bytes={len(body)}-\", IfMatch=obj[\"ETag\"])[\"Body\"]\nelse:\n    raise IOError(f\"{k}: cut short 5 times\")",
            ),
            ("trial.advice.cut", "js") => Borrowed(
                "let body;\nfor (let attempt = 1; !body; attempt++) {\n  const r = await s3.send(new GetObjectCommand({ Bucket: b, Key: k }));\n  try { body = await r.Body.transformToByteArray(); } // a body cut short rejects: read it again\n  catch (e) { if (attempt === 3) throw e; }\n}",
            ),
            ("trial.advice.cut", "go") => Borrowed(
                "out, err := s3c.GetObject(ctx, &s3.GetObjectInput{Bucket: &b, Key: &k})\nif err != nil { return err }\nbody, err := io.ReadAll(out.Body) // cut short: what came, and io.ErrUnexpectedEOF\nout.Body.Close()\nif err != nil { // the rest, of the same object\n    rest, err := s3c.GetObject(ctx, &s3.GetObjectInput{Bucket: &b, Key: &k, Range: aws.String(fmt.Sprintf(\"bytes=%d-\", len(body))), IfMatch: out.ETag})\n    if err != nil { return err }\n    more, err := io.ReadAll(rest.Body)\n    rest.Body.Close()\n    if err != nil { return err }\n    body = append(body, more...)\n}",
            ),
            ("trial.advice.cut", "java") => Borrowed(
                "// getObjectAsBytes reads the body within the request: one cut short is sent again by the SDK's retries\n// (a stream from getObject is yours: on an IOException, read the rest with .range(\"bytes=\" + have + \"-\"))\nbyte[] body = s3.getObjectAsBytes(r -> r.bucket(b).key(k)).asByteArray();",
            ),
            _ => return None,
        })
    };
    [
        "python",
        crate::fixes::ASYNCIO,
        "js",
        "go",
        "java",
        crate::fixes::RUST_AWS,
    ]
    .into_iter()
    .map(|lang| {
        let comment = if lang.starts_with("python") {
            "#"
        } else {
            "//"
        };
        let text = match code(lang) {
            Some(c) => format!("{comment} {said}\n{c}"),
            None => format!("{comment} {said}"),
        };
        crate::fixes::imported(crate::fixes::Fix {
            sdk: lang,
            code: std::borrow::Cow::Owned(text),
            setting: None,
        })
    })
    .collect()
}

/// The fixes of an advice by its phrase's key (`trial.advice.cut`), for
/// [`crate::fixes::catalogue`].
pub(crate) fn advice_fixes(key: &str) -> Vec<crate::fixes::Fix> {
    fixes_for(&Said::new(key, &[]))
}

/// The verdicts that did not survive (broke, degraded) as findings of the
/// clean run: `broke under cut-body: …`, at the program's line that met
/// the fault, with what to change for its SDK. No saving: what a fault
/// costs is not a run's figure. Refused (the policy's doing) and untested
/// (nothing met) are none.
pub fn findings(trials: &[Trial]) -> Vec<crate::episode::Observation> {
    use crate::phrase::p;
    trials
        .iter()
        .filter(|t| matches!(t.standing, Standing::Broke | Standing::Degraded))
        .filter_map(|t| {
            let f = t.finding.as_ref()?;
            let broke = t.standing == Standing::Broke;
            let mut phrases = vec![p(
                if broke {
                    "trial.brokeUnder"
                } else {
                    "trial.degradedUnder"
                },
                &[("scenario", t.asked())],
            )];
            for (i, reason) in f.why.iter().enumerate() {
                if i > 0 {
                    phrases.push(p("trial.then", &[]));
                }
                phrases.extend(reason.iter().filter_map(phrase_of));
            }
            // the request it turned on (its line of code is its caller)
            if let Some(w) = &f.at {
                phrases.push(p(
                    "trial.atRequest",
                    &[("kind", w.kind.clone()), ("key", w.key.clone())],
                ));
            }
            Some(crate::episode::Observation {
                level: if broke { "warn" } else { "info" },
                text: crate::phrase::en(&phrases),
                phrases,
                episodes: Vec::new(),
                impact: t.faults,
                saving: None,
                saving_text: None,
                saves_requests: 0,
                saves_ms: 0.0,
                saves_bytes: 0,
                saved_ids: Vec::new(),
                kept_ids: Vec::new(),
                keeps_bytes: false,
                timed_ids: Vec::new(),
                fixes: f.advice.as_ref().map(fixes_for).unwrap_or_default(),
                // each line that sent one given up, `where`'s first (41.0)
                mend: None,
                callers: if f.callers.is_empty() {
                    f.at.as_ref()
                        .and_then(|w| w.caller.clone())
                        .map(|c| vec![sonde_proxy::callers::Caller::at(c, 1)])
                        .unwrap_or_default()
                } else {
                    f.callers
                        .iter()
                        .map(|(c, n)| sonde_proxy::callers::Caller::at(c.clone(), *n))
                        .collect()
                },
                sdk: f.sdk.clone(),
                identity: t.identity(),
                kind: TRIAL.to_string(),
                seen: Some("could"),
                needs: Some(p("needs.trial", &[])),
                evidence: None,
                saves_cost: 0.0,
                expected: None,
                simulated: None,
                planned: None,
                near_threshold: false,
                hold_only: false,
            })
        })
        .collect()
}

/// The fix loop of a trial's findings ([`findings`]): each scenario against
/// its program's verdict before (its history, this verdict last), fixed
/// when it survives now, open when it still does not, new when it did
/// before (or was not tried).
pub fn changes(trials: &[Trial]) -> Vec<crate::fixloop::FindingChange> {
    use crate::fixloop::{FindingChange, Saving, State};
    let found = findings(trials);
    let failing = |s: Standing| matches!(s, Standing::Broke | Standing::Degraded);
    let mut out: Vec<FindingChange> = trials
        .iter()
        .filter_map(|t| {
            let before = t
                .history
                .len()
                .checked_sub(2)
                .map(|i| t.history[i].standing)
                .is_some_and(failing);
            let id = t.identity();
            let now = found.iter().find(|o| o.identity == id);
            let (state, level, phrases) = match (before, now) {
                (true, Some(o)) => (State::Open, o.level, o.phrases.clone()),
                (false, Some(o)) => (State::New, o.level, o.phrases.clone()),
                (true, None) if t.standing == Standing::Survived => (
                    State::Fixed,
                    "info",
                    vec![crate::phrase::p(
                        "trial.survives",
                        &[("scenario", t.asked())],
                    )],
                ),
                _ => return None,
            };
            Some(FindingChange {
                identity: id,
                state,
                level,
                text: crate::phrase::en(&phrases),
                phrases,
                was: None,
                counts: None,
                predicted: Saving::default(),
                saved_requests: None,
                saved: None,
                saved_text: None,
            })
        })
        .collect();
    out.sort_by_key(|c| c.state);
    out
}

/// Whether an SDK (as [`sonde_proxy::callers::sdk`] names it) sends a request
/// answered 403 RequestTimeTooSkewed again, signed by the answer's clock:
/// the AWS SDKs for Java and JavaScript. botocore (boto3, the AWS CLI) does
/// not.
pub fn retries_skew(sdk: &str) -> bool {
    matches!(
        sdk.split(' ').next().unwrap_or(""),
        "aws-sdk-java" | "aws-sdk-js"
    )
}

/// The scenarios worth a program's time, from what its clean run did: the
/// two every program meets; the skewed clock if its SDK retries it; the
/// lost answer if it writes; the failed completion and the completion
/// answered 500 if it uploads in parts; the body cut short if it downloads
/// one large enough to cut, and the late first byte if it downloads at all;
/// the lost race if it commits on a condition; the stale listing if it
/// lists what it wrote on a store that may answer so (`url` not AWS's:
/// AWS S3 lists what was written since 2020, so no program there meets a
/// stale listing; `--trial=stale-list` still tries one).
pub fn choose(clean: &[Record], url: &str) -> Vec<sonde_proxy::fault::Scenario> {
    let has = |f: &dyn Fn(&Record) -> bool| clean.iter().any(f);
    let mut names = vec!["slowdown", "error"];
    // signed by the program as it sent it: every request sonde let in was,
    // but a presigned URL, signed once by someone else (and a lean reading
    // has no Authorization to look at). Offered only to an SDK known to
    // sign again and retry: to any other it is a "broke" no code can change
    let signed: Vec<&Record> = clean
        .iter()
        .filter(|r| {
            let presigned = r.request_headers().iter().any(|h| {
                h.name.eq_ignore_ascii_case("x-sonde-note") && h.value.starts_with("presigned")
            });
            !presigned && response_header(r, "x-sonde-proxy").is_none()
        })
        .collect();
    if !signed.is_empty()
        && signed
            .iter()
            .all(|r| sonde_proxy::callers::sdk(r).is_some_and(|sdk| retries_skew(&sdk)))
    {
        names.push("skew");
    }
    if has(&|r| r.method == "PUT" || r.method == "POST" || r.method == "DELETE") {
        names.push("lost-answer");
    }
    if has(&|r| r.kind == "CompleteMultipartUpload") {
        names.push("fail-complete");
        names.push("complete-500");
    }
    if has(&|r| {
        r.kind == "GetObject"
            && done(r)
            && r.response_bytes
                .get()
                .is_some_and(|n| sonde_proxy::fault::cut_at(n).is_some())
    }) {
        names.push("cut-body");
    }
    if has(&|r| r.kind == "GetObject" && done(r)) {
        names.push("slow-first-byte");
    }
    // where a 412 means a commit was lost: a table's log, or an update of
    // what was read (`If-Match`). A create of a marker or a lock that loses
    // has lost nothing: what it wanted there is there
    if has(&|r| {
        is_write(r)
            && match condition_of(r) {
                Some(Condition::Match) => true,
                Some(Condition::Create) => sonde_proxy::fault::is_log(r.key.as_deref()),
                None => false,
            }
    }) {
        names.push("lost-race");
    }
    // a listing after a write it would show: of the same bucket, the key
    // under what it lists
    let mut writes: Vec<&Record> = clean
        .iter()
        .filter(|r| sonde_proxy::fault::MAKES_KEY.contains(&r.kind.as_str()) && done(r))
        .collect();
    writes.sort_by_key(|r| (r.time, r.id));
    if !strongly_consistent(url)
        && has(&|l| {
            sonde_proxy::fault::LISTINGS.contains(&l.kind.as_str())
                && done(l)
                && writes.iter().any(|w| {
                    end_of(w) <= l.time
                        && w.bucket == l.bucket
                        && l.query()
                            .iter()
                            .find(|(k, _)| k == "prefix")
                            .is_none_or(|(_, p)| {
                                w.key.as_deref().unwrap_or("").starts_with(p.as_str())
                            })
                })
        })
    {
        names.push("stale-list");
    }
    names
        .into_iter()
        .filter_map(sonde_proxy::fault::scenario)
        .collect()
}

/// Whether the store at `url` lists every write that finished before the
/// listing: AWS S3 (`amazonaws.com`, in every partition) since December 2020.
fn strongly_consistent(url: &str) -> bool {
    let host = url
        .split("://")
        .nth(1)
        .unwrap_or(url)
        .split(['/', ':', '?'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    host.ends_with(".amazonaws.com") || host.ends_with(".amazonaws.com.cn")
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::DateTime;
    use reqlog::Header;

    fn rec(id: u64, at_ms: i64, method: &str, op: &str, key: &str, status: u16) -> Record {
        Record {
            id,
            time: DateTime::from_timestamp_millis(1_700_000_000_000 + at_ms).unwrap(),
            method: method.into(),
            kind: op.into(),
            bucket: Some("b".into()),
            key: Some(key.into()),
            status: Some(status),
            latency_ms: 5.0,
            ..Default::default()
        }
    }

    fn fault(mut r: Record, scenario: &str) -> Record {
        r.rare_mut().injected = Some(scenario.into());
        r.lists_mut()
            .response_headers
            .push(Header::new("x-sonde-fault", scenario));
        r
    }

    fn slowdown() -> sonde_proxy::fault::Scenario {
        sonde_proxy::fault::scenario("slowdown").unwrap()
    }

    fn lost(r: Record, store: u16) -> Record {
        let mut r = fault(r, "lost-answer");
        r.status = Some(500);
        r.lists_mut()
            .response_headers
            .push(Header::new("x-sonde-store-status", store.to_string()));
        r
    }

    fn put(id: u64, at_ms: i64, key: &str, status: u16) -> Record {
        rec(id, at_ms, "PUT", "PutObject", key, status)
    }

    fn get(id: u64, at_ms: i64, key: &str, status: u16) -> Record {
        rec(id, at_ms, "GET", "GetObject", key, status)
    }

    #[test]
    fn a_program_that_retries_survives_and_its_backoff_is_measured() {
        let clean = vec![rec(1, 0, "PUT", "PutObject", "a", 200)];
        let run = vec![
            fault(rec(1, 0, "PUT", "PutObject", "a", 503), "slowdown"),
            rec(2, 105, "PUT", "PutObject", "a", 200),
        ];
        let t = judge(&slowdown(), &clean, 0, &run, 0);
        assert_eq!(t.standing, Standing::Survived, "{:?}", t.reasons());
        assert_eq!((t.faults, t.retried, t.attempts), (1, 1, 2));
        assert_eq!(t.backoff_ms, Some([100.0, 100.0, 100.0]));
        assert_eq!(
            t.line(),
            "1 fault, retried · after 100 ms · 2.0× the requests"
        );
    }

    #[test]
    fn a_write_made_again_under_a_fresh_name_is_its_retry() {
        // a table's writer that names each try's file by a UUID: 41.0 said
        // its first write was given up
        let part = |u: u32| format!("t/part-0-6f1d2c3b-0000-4000-8000-{u:012}.parquet");
        let clean = vec![put(1, 0, &part(1), 200), put(2, 10, &part(2), 200)];
        let refused = |r| fault(r, "slowdown");
        let run = vec![
            refused(put(1, 0, &part(3), 503)),
            put(2, 105, &part(4), 200),
            put(3, 120, &part(5), 200),
        ];
        let t = judge(&slowdown(), &clean, 0, &run, 0);
        assert_eq!(t.standing, Standing::Survived, "{:?}", t.reasons());
        assert_eq!((t.retried, t.dropped_writes), (1, 0));
        // one fewer made than the clean run makes: that one was given up
        let t = judge(&slowdown(), &clean, 0, &run[..2], 0);
        assert_eq!(t.standing, Standing::Broke, "{:?}", t.reasons());
        assert_eq!(t.dropped_writes, 1);
        // made, its answer lost, and made again beside it: there twice
        let lost_answer = sonde_proxy::fault::scenario("lost-answer").unwrap();
        let run = vec![
            lost(put(1, 0, &part(3), 200), 200),
            put(2, 105, &part(4), 200),
            put(3, 120, &part(5), 200),
        ];
        let t = judge(&lost_answer, &clean, 0, &run, 0);
        assert_eq!((t.retried, t.wrote_twice), (1, 1), "{:?}", t.reasons());
    }

    #[test]
    fn a_key_written_twice_on_purpose_is_not_the_retry_of_its_first_write() {
        // write state, poll, write state again: the program's own second
        // write, 313 ms later, is not a retry of the first
        let clean = vec![
            put(1, 0, "state", 200),
            get(2, 100, "job", 200),
            put(3, 313, "state", 200),
        ];
        let run = vec![
            fault(put(1, 0, "state", 503), "slowdown"),
            fault(get(2, 100, "job", 503), "slowdown"),
            put(3, 313, "state", 200),
        ];
        let t = judge(&slowdown(), &clean, 0, &run, 0);
        assert_eq!((t.faults, t.retried), (2, 0), "{}", t.line());
        assert_eq!((t.dropped_writes, t.dropped_reads), (1, 1));
        // where is the first reason's request: 24.0 said "gave up on 1
        // failed read … at PutObject b/state"
        assert!(
            t.reasons()[0].starts_with("gave up on 1 failed read"),
            "{:?}",
            t.reasons()
        );
        assert_eq!(t.at().as_ref().unwrap().kind, "GetObject");
        assert_eq!(t.backoff_ms, None, "its own sleep is no backoff");
        assert_eq!(t.standing, Standing::Broke);
        // the same program, retrying: three answers for the two it means
        let run = vec![
            fault(put(1, 0, "state", 503), "slowdown"),
            put(2, 105, "state", 200),
            get(3, 200, "job", 200),
            put(4, 413, "state", 200),
        ];
        let t = judge(&slowdown(), &clean, 0, &run, 0);
        assert_eq!((t.faults, t.retried, t.attempts), (1, 1, 2));
        assert_eq!(t.standing, Standing::Survived, "{:?}", t.reasons());
        assert_eq!(t.backoff_ms, Some([100.0, 100.0, 100.0]));
    }

    #[test]
    fn a_failed_poll_is_made_good_by_an_answer_after_it_and_called_a_retry_only_when_prompt() {
        let clean: Vec<Record> = (0..4)
            .map(|i| get(i + 1, i as i64 * 100, "job", 200))
            .collect();
        // the first poll fails, and the loop polls on at its own pace: the
        // answer after it is a retry or the next round, and is not called one
        let mut run = vec![fault(get(1, 0, "job", 503), "slowdown")];
        run.extend((1..5).map(|i| get(i + 1, i as i64 * 100, "job", 200)));
        let t = judge(&slowdown(), &clean, 0, &run, 0);
        assert_eq!((t.retried, t.read_again, t.dropped_reads), (0, 1, 0));
        assert_eq!(t.backoff_ms, None, "the loop's sleep is no backoff");
        assert_eq!(t.standing, Standing::Survived);
        assert_eq!(
            t.line(),
            "1 fault, 0 retried, 1 read again later (a key the program reads repeatedly: a retry or its next round) · 1.2× the requests"
        );
        // a loop that polls for a fixed time gets fewer answers when backoff
        // uses the time: nothing was given up
        run.pop();
        run.pop();
        let t = judge(&slowdown(), &clean, 0, &run, 0);
        assert_eq!((t.read_again, t.dropped_reads), (1, 0), "{}", t.line());
        assert_eq!(t.standing, Standing::Survived);
        // sooner than the loop ever asks: a retry
        let mut run = vec![
            fault(get(1, 0, "job", 503), "slowdown"),
            get(2, 15, "job", 200),
        ];
        run.extend((1..4).map(|i| get(i + 2, i as i64 * 100, "job", 200)));
        let t = judge(&slowdown(), &clean, 0, &run, 0);
        assert_eq!((t.retried, t.read_again), (1, 0));
        assert_eq!(t.backoff_ms, Some([10.0, 10.0, 10.0]));
        // a failed read nothing answered after is given up
        let run = vec![
            get(1, 0, "job", 200),
            fault(get(2, 100, "job", 503), "s3-limits"),
        ];
        let t = judge(&slowdown(), &clean, 0, &run, 0);
        assert_eq!((t.retried, t.read_again, t.dropped_reads), (0, 0, 1));
        assert_eq!(t.standing, Standing::Degraded);
    }

    #[test]
    fn two_failures_in_a_row_are_two_retries_or_one_request_given_up() {
        let twice = sonde_proxy::fault::Scenario {
            name: "twice".into(),
            about: String::new(),
            rules: Vec::new(),
        };
        let clean = vec![put(1, 0, "a", 200)];
        let run = vec![
            fault(put(1, 0, "a", 503), "twice"),
            fault(put(2, 105, "a", 503), "twice"),
            put(3, 310, "a", 200),
        ];
        let t = judge(&twice, &clean, 0, &run, 0);
        assert_eq!((t.faults, t.retried, t.attempts), (2, 2, 3));
        assert_eq!(t.standing, Standing::Survived);
        // one retry, then it gave up: the second failure was never made good
        let t = judge(&twice, &clean, 0, &run[..2], 0);
        assert_eq!((t.faults, t.retried, t.dropped_writes), (2, 1, 1));
        assert_eq!(t.attempts, 2);
        assert_eq!(t.standing, Standing::Broke);
    }

    #[test]
    fn an_upload_started_again_under_a_new_id_retries_its_parts() {
        let part = |id, at, upload: &str, status| {
            let mut r = rec(id, at, "PUT", "UploadPart", "big", status);
            r.lists_mut().query = vec![
                ("partNumber".into(), "1".into()),
                ("uploadId".into(), upload.into()),
            ];
            r
        };
        let clean = vec![part(1, 0, "u1", 200)];
        let run = vec![
            fault(part(1, 0, "u1", 503), "slowdown"),
            part(2, 205, "u2", 200),
        ];
        let t = judge(&slowdown(), &clean, 0, &run, 0);
        assert_eq!((t.faults, t.retried), (1, 1));
        assert_eq!(t.backoff_ms.map(|b| b[1]), Some(200.0));
    }

    #[test]
    fn a_request_the_clean_run_never_sent_is_retried_by_an_answer_after_it() {
        // keys named by the clock: the clean run's are other keys
        let clean = vec![put(1, 0, "out/1700", 200)];
        let run = vec![
            fault(put(1, 0, "out/1800", 503), "slowdown"),
            put(2, 105, "out/1800", 200),
        ];
        assert_eq!(judge(&slowdown(), &clean, 0, &run, 0).retried, 1);
        // an answer before the failure is not its retry
        let limits = sonde_proxy::fault::scenario("s3-limits").unwrap();
        let run = vec![
            put(1, 0, "out/1800", 200),
            fault(put(2, 5, "out/1800", 503), "s3-limits"),
        ];
        let t = judge(&limits, &clean, 0, &run, 0);
        assert_eq!((t.retried, t.dropped_writes), (0, 1));
    }

    #[test]
    fn two_batches_of_deletes_are_two_requests() {
        let batch = |id, at, body: &str, status| {
            let mut r = rec(id, at, "POST", "DeleteObjects", "", status);
            r.key = None;
            r.lists_mut().query = vec![("delete".into(), "".into())];
            r.rare_mut().request_body = Some(body.into());
            r
        };
        let clean = vec![batch(1, 0, "<a/>", 200), batch(2, 50, "<b/>", 200)];
        // the first batch fails and is never sent again; the second goes through
        let run = vec![
            fault(batch(1, 0, "<a/>", 503), "slowdown"),
            fault(batch(2, 50, "<b/>", 503), "slowdown"),
            batch(3, 160, "<b/>", 200),
        ];
        let t = judge(&slowdown(), &clean, 0, &run, 0);
        assert_eq!((t.faults, t.retried, t.dropped_writes), (2, 1, 1));
        assert_eq!(t.standing, Standing::Broke);
    }

    #[test]
    fn a_write_dropped_in_silence_is_broke_and_a_read_given_up_is_degraded() {
        let clean = vec![rec(1, 0, "PUT", "PutObject", "a", 200)];
        let run = vec![fault(rec(1, 0, "PUT", "PutObject", "a", 503), "slowdown")];
        let t = judge(&slowdown(), &clean, 0, &run, 0);
        assert_eq!(t.standing, Standing::Broke);
        assert_eq!(
            t.reasons()[0],
            "gave up on 1 failed write, and the program exited 0"
        );

        let clean = vec![rec(1, 0, "GET", "GetObject", "a", 200)];
        let run = vec![fault(rec(1, 0, "GET", "GetObject", "a", 503), "slowdown")];
        let t = judge(&slowdown(), &clean, 0, &run, 0);
        assert_eq!(t.standing, Standing::Degraded);
        assert_eq!(t.reasons()[0], "gave up on 1 failed read");
    }

    /// What the requests cannot say: every request answered, the exit the
    /// clean run's, and an output the clean run leaves never written.
    #[test]
    fn an_output_the_clean_run_leaves_and_this_run_never_wrote_is_broke() {
        let clean = vec![
            get(1, 0, "in/a", 200),
            put(2, 10, "out/part-1.json", 200),
            put(3, 20, "out/_SUCCESS", 200),
        ];
        // the read failed, the program caught it, skipped its output and
        // exited 0: by its requests, a read given up (degraded)
        let run = vec![fault(get(1, 0, "in/a", 503), "slowdown")];
        let t = judge(&slowdown(), &clean, 0, &run, 0);
        assert_eq!(t.standing, Standing::Broke, "{}", t.line());
        let why = t.reasons().join(" | ");
        assert!(
            why.contains("2 objects the clean run leaves were never written (b/out/_SUCCESS)"),
            "{why}"
        );
        // one part fewer of several, its kind still written: not said (a
        // writer that flushes by the clock leaves more or fewer)
        let clean = vec![
            put(1, 0, "wal/1.sst", 200),
            put(2, 10, "wal/2.sst", 200),
            get(3, 20, "x", 200),
        ];
        let run = vec![
            put(1, 0, "wal/1.sst", 200),
            fault(get(3, 20, "x", 503), "slowdown"),
            get(4, 300, "x", 200),
        ];
        let t = judge(&slowdown(), &clean, 0, &run, 0);
        assert_eq!(t.standing, Standing::Survived, "{}", t.line());
        // files named by their hash, or by chance, spread over folders: the
        // same however named, and one never written is still said (55.0)
        let (a, b) = ("ab12".repeat(16), "0c9f".repeat(16));
        let of = |h: &str| put(1, 0, &format!("r/data/{}/{h}", &h[..2]), 200);
        let clean = vec![of(&a), get(3, 20, "x", 200)];
        let read = || {
            [
                fault(get(3, 20, "x", 503), "slowdown"),
                get(4, 300, "x", 200),
            ]
        };
        let run: Vec<_> = [of(&b)].into_iter().chain(read()).collect();
        let t = judge(&slowdown(), &clean, 0, &run, 0);
        assert_eq!(t.standing, Standing::Survived, "{}", t.line());
        let t = judge(&slowdown(), &clean, 0, &read(), 0);
        assert_eq!(t.standing, Standing::Broke, "{}", t.line());
        // … a name that may be chance's and may be not: not known
        let clean = vec![put(1, 0, "o/tmpk3j9xab.csv", 200), get(3, 20, "x", 200)];
        let run: Vec<_> = [put(1, 0, "o/tmpq0f2zcd.csv", 200)]
            .into_iter()
            .chain(read())
            .collect();
        let t = judge(&slowdown(), &clean, 0, &run, 0);
        assert_eq!(t.standing, Standing::Unclear, "{}", t.line());
        // written under the run's own name, and again after a fault: there
        let clean = vec![put(1, 0, "t-clean/out", 200)];
        let run = vec![
            fault(put(1, 0, "t-slowdown/out", 503), "slowdown"),
            put(2, 300, "t-slowdown/out", 200),
        ];
        let t = judge(&slowdown(), &clean, 0, &run, 0);
        assert_eq!(t.standing, Standing::Survived, "{}", t.line());
        // an exit unlike the clean run's already says why: not said twice
        let run = vec![fault(get(1, 0, "in/a", 503), "slowdown")];
        let clean = vec![get(1, 0, "in/a", 200), put(2, 10, "out/a", 200)];
        let t = judge(&slowdown(), &clean, 0, &run, 1);
        assert!(
            !t.reasons().join(" ").contains("never written"),
            "{:?}",
            t.reasons()
        );
    }

    #[test]
    fn an_exit_unlike_the_clean_runs_is_broke() {
        let clean = vec![rec(1, 0, "PUT", "PutObject", "a", 200)];
        let run = vec![fault(rec(1, 0, "PUT", "PutObject", "a", 503), "slowdown")];
        let t = judge(&slowdown(), &clean, 0, &run, 1);
        assert_eq!(t.standing, Standing::Broke);
        assert!(t.reasons().iter().any(|r| r.starts_with("exited 1")));
        // a program that fails without faults too is not broken by them
        let t = judge(&slowdown(), &clean, 1, &run, 1);
        assert_ne!(t.standing, Standing::Survived);
    }

    #[test]
    fn a_lost_answer_retried_is_a_write_made_twice() {
        let s = sonde_proxy::fault::scenario("lost-answer").unwrap();
        let clean = vec![rec(1, 0, "PUT", "PutObject", "a", 200)];
        let run = vec![
            lost(put(1, 0, "a", 500), 200),
            rec(2, 50, "PUT", "PutObject", "a", 200),
        ];
        let t = judge(&s, &clean, 0, &run, 0);
        assert_eq!((t.standing, t.wrote_twice), (Standing::Survived, 1));
    }

    #[test]
    fn a_retry_the_store_refused_is_not_a_second_write_and_says_why_it_broke() {
        let s = sonde_proxy::fault::scenario("lost-answer").unwrap();
        let complete = |id, at, status| {
            let mut r = rec(id, at, "POST", "CompleteMultipartUpload", "big", status);
            r.lists_mut().query = vec![("uploadId".into(), "u1".into())];
            r
        };
        let mut create = rec(1, 0, "POST", "CreateMultipartUpload", "big", 200);
        create.lists_mut().query = vec![("uploads".into(), "".into())];
        let clean = vec![create.clone(), complete(2, 10, 200)];
        let mut refused = complete(3, 120, 404);
        refused.rare_mut().error_body = Some("<Error><Code>NoSuchUpload</Code></Error>".into());
        let run = vec![create, lost(complete(2, 10, 500), 200), refused];
        let t = judge(&s, &clean, 0, &run, 1);
        assert_eq!(t.wrote_twice, 0, "the store refused the second");
        assert_eq!(t.left_uploads, 0, "the store completed it");
        assert_eq!((t.faults, t.retried), (1, 1));
        assert_eq!(t.standing, Standing::Broke);
        assert_eq!(
            t.reasons(),
            [
                "exited 1 (the clean run exited 0)",
                "the retried CompleteMultipartUpload was answered 404 NoSuchUpload: the upload had completed"
            ]
        );
        // a program that reads the 404 as its own success survived
        let t = judge(&s, &clean, 0, &run, 0);
        assert_eq!(t.standing, Standing::Survived, "{:?}", t.reasons());
    }

    #[test]
    fn a_lost_answer_never_asked_about_again_is_a_write_and_a_read_is_a_read() {
        let s = sonde_proxy::fault::scenario("lost-answer").unwrap();
        let clean = vec![
            put(1, 0, "a", 200),
            put(2, 10, "b", 200),
            get(3, 20, "a", 200),
        ];
        let run = vec![
            lost(put(1, 0, "a", 500), 200),
            lost(put(2, 10, "b", 500), 200),
            lost(get(3, 20, "a", 500), 200),
        ];
        let t = judge(&s, &clean, 0, &run, 0);
        assert_eq!(
            (t.dropped_writes, t.lost_writes, t.dropped_reads),
            (2, 2, 1)
        );
        assert_eq!(t.wrote_twice, 0);
        assert_eq!(t.standing, Standing::Broke);
        assert!(
            t.reasons().contains(
                &"2 writes answered 500 and not retried; the store has them, and the program exited 0"
                    .to_string()
            ),
            "{:?}",
            t.reasons()
        );
        // a read whose answer was lost and was read again is not "written twice"
        let run = vec![lost(get(3, 20, "a", 500), 200), get(4, 130, "a", 200)];
        let t = judge(&s, &clean[2..], 0, &run, 0);
        assert_eq!((t.wrote_twice, t.retried), (0, 1));
    }

    #[test]
    fn jitter_is_judged_among_the_waits_before_one_attempt() {
        let twice = sonde_proxy::fault::Scenario {
            name: "twice".into(),
            about: String::new(),
            rules: Vec::new(),
        };
        // a fixed 1 s, then 2 s: four requests, each failed twice
        let fixed = |first: &[i64], second: &[i64]| {
            let (mut clean, mut run) = (Vec::new(), Vec::new());
            for k in 0..first.len() {
                let key = format!("k{k}");
                clean.push(put(k as u64, 0, &key, 200));
                let base = k as u64 * 10 + 100;
                run.push(fault(put(base, 0, &key, 503), "twice"));
                run.push(fault(put(base + 1, 5 + first[k], &key, 503), "twice"));
                run.push(put(base + 2, 10 + first[k] + second[k], &key, 200));
            }
            judge(&twice, &clean, 0, &run, 0)
        };
        let t = fixed(&[1000, 1001, 1002, 1000], &[2000, 2001, 2003, 2000]);
        assert_eq!(t.jitter, Some(false), "1 s then 2 s is a backoff in step");
        assert_eq!(
            t.line(),
            "8 faults, all retried · after 1.00 s to 2.00 s (in step) · 3.0× the requests"
        );
        let t = fixed(&[100, 480, 900, 250], &[300, 1900, 800, 1200]);
        assert_eq!(t.jitter, Some(true));
        // three waits before each attempt say neither: the range alone
        let t = fixed(&[100, 480, 900], &[300, 1900, 800]);
        assert_eq!(t.jitter, None);
        assert_eq!(
            t.line(),
            "6 faults, all retried · after 100 ms to 1.90 s · 3.0× the requests"
        );
    }

    /// botocore's user agent, in a retry mode.
    fn boto(mut r: Record, mode: &str) -> Record {
        r.lists_mut().request_headers.push(Header::new(
            "user-agent",
            format!("Boto3/1.44.2 md/Botocore#1.44.2 ua/2.1 os/linux#6.8.0 cfg/retry-mode#{mode} Botocore/1.44.2"),
        ));
        r
    }

    #[test]
    fn retries_stopped_partway_are_a_quota_run_out_not_too_few_attempts() {
        // ten writes failed once each: the first five sent again, the five
        // after them not
        let clean: Vec<Record> = (0..10).map(|k| put(k, 0, &format!("k{k}"), 200)).collect();
        let mut run = Vec::new();
        for k in 0..10u64 {
            let key = format!("k{k}");
            let base = 100 + k as i64 * 10;
            run.push(boto(
                fault(put(100 + k * 2, base, &key, 503), "slowdown"),
                "standard",
            ));
            if k < 5 {
                run.push(boto(put(101 + k * 2, base + 8, &key, 200), "standard"));
            }
        }
        let t = judge(&slowdown(), &clean, 0, &run, 0);
        assert_eq!(t.retry_mode.as_deref(), Some("standard"));
        assert_eq!(t.retries_stopped, Some(RetriesStopped::Quota));
        let advice = t.finding.as_ref().and_then(|f| f.advice.clone()).unwrap();
        assert_eq!(advice.key, "trial.advice.quota");
        assert_eq!(advice.args["n"].as_ref() as &str, "5");
        assert_eq!(advice.args["m"].as_ref() as &str, "5");
        let fixes = fixes_for(&advice);
        let python = fixes.iter().find(|f| f.sdk == "python").unwrap();
        assert!(
            python.code.contains("\"mode\": \"adaptive\""),
            "{}",
            python.code
        );
        assert!(!python.code.contains("max_attempts"), "{}", python.code);
        assert!(
            t.line()
                .starts_with("10 faults, 5 retried (standard retry mode)"),
            "{}",
            t.line()
        );
        let j = serde_json::to_value(t.verdict()).unwrap();
        assert_eq!(
            (j["retryMode"].as_str(), j["retriesStopped"].as_str()),
            (Some("standard"), Some("quota"))
        );

        // none sent again: retries off, and the advice turns them on
        let off: Vec<Record> = run.iter().filter(|r| faulted(r)).cloned().collect();
        let t = judge(&slowdown(), &clean, 0, &off, 0);
        assert_eq!(t.retries_stopped, Some(RetriesStopped::Off));
        let advice = t.finding.as_ref().and_then(|f| f.advice.clone()).unwrap();
        assert_eq!(advice.key, "trial.advice.retries");

        // each given up after its third attempt: the attempts, and the
        // setting that allows more
        let mut run = Vec::new();
        for k in 0..4u64 {
            let key = format!("k{k}");
            for a in 0..3u64 {
                run.push(boto(
                    fault(
                        put(100 + k * 3 + a, 100 + (k * 30 + a * 9) as i64, &key, 503),
                        "slowdown",
                    ),
                    "standard",
                ));
            }
        }
        let t = judge(&slowdown(), &clean[..4], 0, &run, 0);
        assert_eq!(t.retries_stopped, Some(RetriesStopped::Attempts));
        let advice = t.finding.as_ref().and_then(|f| f.advice.clone()).unwrap();
        assert_eq!(advice.key, "trial.advice.attempts");
        assert_eq!(advice.args["n"].as_ref() as &str, "3");
        assert!(advice.args["setting"].contains("\"total_max_attempts\": 6"));

        // 39's review: legacy mode's 5 attempts were advised as
        // `max_attempts: 5`, the number it had made. More than it made, in
        // standard mode; and each write was sent, and given up on
        let mut run = Vec::new();
        for k in 0..4u64 {
            let key = format!("k{k}");
            for a in 0..5u64 {
                run.push(boto(
                    fault(
                        put(100 + k * 5 + a, 100 + (k * 50 + a * 9) as i64, &key, 503),
                        "slowdown",
                    ),
                    "legacy",
                ));
            }
        }
        let t = judge(&slowdown(), &clean[..4], 1, &run, 1);
        assert_eq!((t.retried, t.dropped_writes, t.attempts), (16, 4, 5));
        assert_eq!(t.reasons()[0], "gave up on 4 failed writes");
        let advice = t.advice().unwrap();
        assert_eq!(
            advice.en(),
            "boto3 1.44 gave up on each failed request after 5 attempts: if the store fails for longer, allow 10, in standard mode (boto3.client(\"s3\", config=Config(retries={\"mode\": \"standard\", \"total_max_attempts\": 10})))"
        );
        let fix = fixes_for(&advice);
        assert!(
            fix[0].code.contains("\"total_max_attempts\": 10"),
            "{}",
            fix[0].code
        );
    }

    /// 38.0's review: a quota's advice counted each attempt sent again, not
    /// each failure; and a program whose first client retries and whose
    /// second does not read as a quota run out.
    #[test]
    fn retries_stopped_count_failures_and_are_read_of_each_client() {
        let clean: Vec<Record> = (0..10).map(|k| put(k, 0, &format!("k{k}"), 200)).collect();
        // five writes failed twice each, then made; five after them never
        // sent again: 5 failures sent again, not 10 attempts
        let mut run = Vec::new();
        for k in 0..10u64 {
            let key = format!("k{k}");
            let base = 100 + k as i64 * 10;
            run.push(boto(
                fault(put(100 + k * 3, base, &key, 503), "slowdown"),
                "standard",
            ));
            if k < 5 {
                run.push(boto(
                    fault(put(101 + k * 3, base + 3, &key, 503), "slowdown"),
                    "standard",
                ));
                run.push(boto(put(102 + k * 3, base + 8, &key, 200), "standard"));
            }
        }
        let t = judge(&slowdown(), &clean, 0, &run, 0);
        assert_eq!(t.retries_stopped, Some(RetriesStopped::Quota));
        let advice = t.finding.as_ref().and_then(|f| f.advice.clone()).unwrap();
        assert_eq!(advice.key, "trial.advice.quota");
        assert_eq!(advice.args["n"].as_ref() as &str, "5");
        assert_eq!(advice.args["m"].as_ref() as &str, "5");

        // the first five by boto3, sent again; the five after by a client
        // with no retries (a raw HTTP client on presigned URLs): retries off
        let mut run = Vec::new();
        for k in 0..10u64 {
            let key = format!("k{k}");
            let base = 100 + k as i64 * 10;
            let failed = fault(put(100 + k * 2, base, &key, 503), "slowdown");
            if k < 5 {
                run.push(boto(failed, "standard"));
                run.push(boto(put(101 + k * 2, base + 8, &key, 200), "standard"));
            } else {
                run.push(failed);
            }
        }
        let t = judge(&slowdown(), &clean, 0, &run, 0);
        assert_eq!(t.retries_stopped, Some(RetriesStopped::Off));
        let advice = t.finding.as_ref().and_then(|f| f.advice.clone()).unwrap();
        assert_ne!(advice.key, "trial.advice.quota");
    }

    #[test]
    fn a_retry_sooner_than_the_store_asked_is_said() {
        let clean = vec![put(1, 0, "a", 200), put(2, 0, "b", 200)];
        let asked = |mut r: Record| {
            r.lists_mut()
                .response_headers
                .push(Header::new("x-amz-retry-after", "500"));
            r
        };
        let run: Vec<Record> = vec![
            asked(fault(put(1, 0, "a", 503), "slowdown")),
            put(2, 105, "a", 200),
            asked(fault(put(3, 1000, "b", 503), "slowdown")),
            put(4, 1600, "b", 200),
        ];
        // an SDK that does not say who it is: the wait asked is said, a
        // retry sooner is not its defect (38.0's review)
        let t = judge(&slowdown(), &clean, 0, &run, 0);
        assert_eq!((t.retry_after_ms, t.retry_after_early), (Some(500), 0));
        assert!(!t.line().contains("sooner than"), "{}", t.line());
        let legacy: Vec<Record> = run.iter().cloned().map(|r| boto(r, "legacy")).collect();
        let t = judge(&slowdown(), &clean, 0, &legacy, 0);
        assert_eq!(t.retry_after_early, 0);
        // botocore's standard mode waits as asked: one sooner is said
        let run: Vec<Record> = run.into_iter().map(|r| boto(r, "standard")).collect();
        let t = judge(&slowdown(), &clean, 0, &run, 0);
        assert_eq!((t.retry_after_ms, t.retry_after_early), (Some(500), 1));
        assert_eq!(t.standing, Standing::Survived, "said, not held against it");
        assert!(
            t.line()
                .contains("1 retry sent sooner than the 500 ms the store asked for"),
            "{}",
            t.line()
        );
        assert_eq!(t.retries_stopped, None);
    }

    /// An attempt as the SDK numbers it: its call's id and its number.
    fn call(mut r: Record, id: &str, n: u32) -> Record {
        r.lists_mut().request_headers.extend([
            Header::new("amz-sdk-invocation-id", id),
            Header::new("amz-sdk-request", format!("attempt={n}; max=3")),
        ]);
        r
    }

    /// 39's review: three GETs, each failed at its 3 attempts and given
    /// up, read as 9 reads never sent again, and "turn its retries on" said
    /// to a program in standard mode. Each call's first attempts were sent
    /// again; each was given up after 3.
    #[test]
    fn a_read_given_up_after_its_attempts_was_sent_again_until_then() {
        let clean: Vec<Record> = (0..3)
            .map(|k| get(k + 1, k as i64 * 10, &format!("s1/{k}"), 200))
            .collect();
        let mut run = Vec::new();
        for k in 0..3u64 {
            for n in 1..=3u32 {
                let r = fault(
                    get(
                        k * 3 + n as u64,
                        (k * 3000 + n as u64 * 900) as i64,
                        &format!("s1/{k}"),
                        503,
                    ),
                    "slowdown",
                );
                run.push(boto(call(r, &format!("c{k}"), n), "standard"));
            }
        }
        let t = judge(&slowdown(), &clean, 0, &run, 0);
        assert_eq!(
            (t.faults, t.retried, t.dropped_reads, t.attempts),
            (9, 6, 3, 3),
            "{}",
            t.line()
        );
        assert_eq!(t.retries_stopped, Some(RetriesStopped::Attempts));
        assert_eq!(t.reasons()[0], "gave up on 3 failed reads");
        let advice = t.advice().unwrap();
        assert_eq!(advice.key, "trial.advice.attempts");
        assert_eq!(advice.args["n"], "3");

        // one list among writes that the store refused: the list's three
        // attempts are one read given up after 3, as the writes are
        let mut clean: Vec<Record> = (0..4)
            .map(|k| put(k + 1, k as i64 * 10, &format!("w{k}"), 200))
            .collect();
        clean.push(rec(9, 100, "GET", "ListObjectsV2", "", 200));
        let mut run = Vec::new();
        for (k, (method, op, key)) in [
            ("PUT", "PutObject", "w0"),
            ("PUT", "PutObject", "w1"),
            ("PUT", "PutObject", "w2"),
            ("PUT", "PutObject", "w3"),
            ("GET", "ListObjectsV2", ""),
        ]
        .into_iter()
        .enumerate()
        {
            for n in 1..=3u32 {
                let at = (k * 3000) as i64 + n as i64 * 900;
                let r = fault(
                    rec(k as u64 * 3 + n as u64, at, method, op, key, 503),
                    "slowdown",
                );
                run.push(boto(call(r, &format!("c{k}"), n), "standard"));
            }
        }
        let t = judge(&slowdown(), &clean, 1, &run, 1);
        assert_eq!((t.dropped_reads, t.dropped_writes, t.attempts), (1, 4, 3));
        assert_eq!(t.retries_stopped, Some(RetriesStopped::Attempts));
        assert_eq!(t.advice().unwrap().key, "trial.advice.attempts");
    }

    /// 39's review: a list the program makes three times, its first call
    /// given up: the program's next call, 3 ms after, is no retry sent
    /// sooner than the store asked.
    #[test]
    fn the_programs_next_call_is_no_retry_sent_sooner_than_asked() {
        let list = |id, at, status| rec(id, at, "GET", "ListObjectsV2", "", status);
        let clean: Vec<Record> = (0..3).map(|k| list(k + 1, k as i64 * 10, 200)).collect();
        let asked = |mut r: Record| {
            r.lists_mut()
                .response_headers
                .push(Header::new("x-amz-retry-after", "500"));
            r
        };
        let failed = |id, at| asked(fault(list(id, at, 503), "slowdown"));
        let run: Vec<Record> = [
            call(failed(1, 0), "c1", 1),
            call(failed(2, 600), "c1", 2),
            call(failed(3, 1300), "c1", 3),
            call(failed(4, 1308), "c2", 1),
            call(failed(5, 1900), "c2", 2),
            call(list(6, 2500, 200), "c2", 3),
            call(list(7, 2510, 200), "c3", 1),
        ]
        .into_iter()
        .map(|r| boto(r, "standard"))
        .collect();
        let t = judge(&slowdown(), &clean, 0, &run, 0);
        assert_eq!(
            (t.retry_after_ms, t.retry_after_early),
            (Some(500), 0),
            "{}",
            t.line()
        );
        // 40.0 (eval39 F6): its first call raised to the program, which
        // got two lists of its three: given up, not survived ("4 retried,
        // 1 read again later"); c2's third attempt is the SDK's retry
        assert_eq!(
            (
                t.faults,
                t.retried,
                t.read_again,
                t.dropped_reads,
                t.attempts
            ),
            (5, 4, 0, 1, 3),
            "{}",
            t.line()
        );
        assert_ne!(t.standing, Standing::Survived, "{}", t.line());
        assert_eq!(t.reasons()[0], "gave up on 1 failed read");
        assert_eq!(t.advice().unwrap().key, "trial.advice.attempts");
        // the program calling it again itself, as many lists as its clean
        // run's: made good
        let mut run = run;
        let again: Vec<Record> = run.drain(3..).collect();
        run.push(boto(call(list(8, 1310, 200), "c1b", 1), "standard"));
        for (i, r) in again.into_iter().enumerate() {
            let mut r = r;
            r.id = 9 + i as u64;
            r.time += chrono::Duration::milliseconds(10);
            run.push(r);
        }
        let t = judge(&slowdown(), &clean, 0, &run, 0);
        assert_eq!(t.dropped_reads, 0, "{}", t.line());
        assert_eq!(t.standing, Standing::Survived, "{:?}", t.reasons());
    }

    /// 40's review (Codex): calls made at once interleave, `A/1:503,
    /// B/1:200, A/2:200, C/1:503`: A's own retry after B's call made it
    /// good, and only C (nothing after it) is given up.
    #[test]
    fn a_call_whose_own_retry_comes_after_another_call_gave_nothing_up() {
        let list = |id, at, status| rec(id, at, "GET", "ListObjectsV2", "", status);
        let clean: Vec<Record> = (0..3).map(|k| list(k + 1, k as i64 * 10, 200)).collect();
        let failed = |id, at| fault(list(id, at, 503), "slowdown");
        let run: Vec<Record> = [
            call(failed(1, 0), "a", 1),
            call(list(2, 5, 200), "b", 1),
            call(list(3, 400, 200), "a", 2),
            call(failed(4, 900), "c", 1),
        ]
        .into_iter()
        .map(|r| boto(r, "standard"))
        .collect();
        let t = judge(&slowdown(), &clean, 0, &run, 0);
        assert_eq!((t.retried, t.dropped_reads), (1, 1), "{}", t.line());
    }

    /// 40's review: a loop that polls a key for a fixed time, its first
    /// call given up after its 3 attempts and caught: the backoff used the
    /// time, so it made fewer calls than its clean run (7 of 10), and gave
    /// nothing up.
    #[test]
    fn a_poll_for_a_fixed_time_that_makes_fewer_calls_gave_nothing_up() {
        let clean: Vec<Record> = (0..10)
            .map(|i| get(i + 1, i as i64 * 500, "k", 200))
            .collect();
        let mut run: Vec<Record> = (1..=3u32)
            .map(|n| {
                let r = fault(get(n as u64, n as i64 * 400, "k", 503), "slowdown");
                call(r, "c0", n)
            })
            .collect();
        run.extend((1..=6u64).map(|c| {
            call(
                get(3 + c, 1500 + c as i64 * 500, "k", 200),
                &format!("c{c}"),
                1,
            )
        }));
        let run: Vec<Record> = run.into_iter().map(|r| boto(r, "standard")).collect();
        let t = judge(&slowdown(), &clean, 0, &run, 0);
        assert_eq!(
            (t.retried, t.read_again, t.dropped_reads),
            (2, 1, 0),
            "{}",
            t.line()
        );
        assert_eq!(t.standing, Standing::Survived, "{:?}", t.reasons());
    }

    /// 39's review: Go v2, Java v2, JS v3 and the AWS CLI wait as
    /// `x-amz-retry-after` asks from their 2026 defaults, and botocore
    /// before 1.44 does not: each judged by its version, Rust's unknown.
    #[test]
    fn a_retry_sooner_than_asked_is_held_to_the_sdks_that_wait_by_version() {
        let clean = vec![put(1, 0, "a", 200), put(2, 0, "b", 200)];
        let asked = |mut r: Record, name: &str, v: &str| {
            r.lists_mut().response_headers.push(Header::new(name, v));
            r
        };
        let early = |ua: &str, header: (&str, &str)| {
            let by = |mut r: Record| {
                r.lists_mut()
                    .request_headers
                    .push(Header::new("user-agent", ua));
                r
            };
            let run: Vec<Record> = vec![
                asked(fault(put(1, 0, "a", 503), "slowdown"), header.0, header.1),
                put(2, 105, "a", 200),
                put(3, 300, "b", 200),
            ]
            .into_iter()
            .map(by)
            .collect();
            let t = judge(&slowdown(), &clean, 0, &run, 0);
            (t.retry_after_ms, t.retry_after_early)
        };
        let amz = ("x-amz-retry-after", "500");
        for (ua, n) in [
            ("aws-sdk-go-v2/1.48.0 ua/2.1 os/linux lang/go#1.25", 1),
            ("aws-sdk-go-v2/1.47.3 ua/2.1 os/linux lang/go#1.25", 0),
            ("aws-sdk-java/2.58.0 ua/2.1 cfg/retry-mode#standard", 1),
            ("aws-sdk-java/2.58.0 ua/2.1 cfg/retry-mode#legacy", 0),
            ("aws-sdk-java/2.57.9 ua/2.1 cfg/retry-mode#standard", 0),
            ("aws-sdk-js/3.1166.0 ua/2.1 cfg/retry-mode#standard", 1),
            ("aws-sdk-js/3.1100.0 ua/2.1 cfg/retry-mode#standard", 0),
            (
                "aws-cli/2.40.0 md/awscrt#0.27 ua/2.1 cfg/retry-mode#standard",
                1,
            ),
            (
                "aws-cli/2.39.1 md/awscrt#0.27 ua/2.1 cfg/retry-mode#standard",
                0,
            ),
            // botocore before 1.44, its standard mode chosen: no header read
            (
                "Boto3/1.43.2 md/Botocore#1.43.2 ua/2.1 cfg/retry-mode#standard Botocore/1.43.2",
                0,
            ),
            ("aws-sdk-python/0.14.0 ua/2.1 lang/python#3.13", 1),
            ("aws-sdk-rust/1.3.9 ua/2.1 api/s3#1.120.0 os/linux", 0),
        ] {
            assert_eq!(early(ua, amz), (Some(500), n), "{ua}");
        }
        // the standard Retry-After, in seconds (Ceph 21.2's rate limits):
        // the wait it asks is said; only JS v3 is known to wait for it
        let plain = ("Retry-After", "1");
        assert_eq!(early("aws-sdk-js/3.1166.0 ua/2.1", plain), (Some(1000), 1));
        assert_eq!(
            early("aws-sdk-go-v2/1.48.0 ua/2.1 os/linux", plain),
            (Some(1000), 0)
        );
    }

    #[test]
    fn a_range_is_printed_only_when_its_ends_read_differently() {
        let clean = vec![put(1, 0, "a", 200), put(2, 0, "b", 200)];
        let run = vec![
            fault(put(1, 0, "a", 503), "slowdown"),
            fault(put(2, 0, "b", 503), "slowdown"),
            put(3, 1021, "a", 200),
            put(4, 1024, "b", 200),
        ];
        let line = judge(&slowdown(), &clean, 0, &run, 0).line();
        assert!(line.contains("after 1.02 s ·"), "{line}");
        assert!(!line.contains(" to "), "{line}");
    }

    #[test]
    fn a_fault_no_retry_is_owed_for_is_judged_by_the_exit_alone() {
        let s = sonde_proxy::fault::Scenario {
            name: "gone".into(),
            about: "404 NoSuchKey".into(),
            rules: Vec::new(),
        };
        let clean = vec![get(1, 0, "a", 200)];
        let run = vec![fault(get(1, 0, "a", 404), "gone")];
        let t = judge(&s, &clean, 0, &run, 0);
        assert_eq!((t.faults, t.not_retryable, t.retried), (1, 1, 0));
        assert_eq!((t.dropped_reads, t.dropped_writes), (0, 0));
        assert_eq!(t.standing, Standing::Survived);
        assert_eq!(t.line(), "1 fault, none a retry is owed for");
        let t = judge(&s, &clean, 0, &run, 3);
        assert_eq!(t.standing, Standing::Broke);
        assert_eq!(t.line(), "1 fault, none a retry is owed for");
        let o = &findings(std::slice::from_ref(&t))[0];
        assert_eq!(
            o.text,
            "broke under gone: exited 3 (the clean run exited 0) (at GetObject b/a)"
        );
        assert_eq!(t.at().unwrap().key, "b/a");
        assert!(o.fixes.is_empty(), "no advice: nothing to change in code");
        assert_eq!(t.advice(), None, "a 404 is not to be sent again");
        // a 429 is owed one
        let run = vec![fault(get(1, 0, "a", 429), "gone")];
        assert_eq!(judge(&s, &clean, 0, &run, 0).dropped_reads, 1);
    }

    #[test]
    fn a_delay_prints_the_time_it_took_against_the_clean_runs() {
        let s = sonde_proxy::fault::scenario("slow").unwrap();
        let clean = vec![get(1, 0, "a", 200), get(2, 100, "b", 200)];
        let mut run = vec![get(1, 0, "a", 200), get(2, 400, "b", 200)];
        for r in &mut run {
            r.rare_mut().injected = Some("slow".into());
            r.latency_ms = 305.0;
        }
        let t = judge(&s, &clean, 0, &run, 0);
        assert_eq!(
            (t.standing, t.faults, t.delayed),
            (Standing::Survived, 0, 2)
        );
        assert_eq!((t.clean_wall_ms, t.wall_ms), (105.0, 705.0));
        assert_eq!(t.line(), "2 delayed · took 705 ms (the clean run 105 ms)");
    }

    #[test]
    fn removing_a_runs_trials_removes_its_own_files_and_nothing_a_file_names() {
        let dir = tempfile::tempdir().unwrap();
        let run = dir.path().join("run.sonde");
        let other = dir.path().join("run-2.sonde");
        let trials = folder_for(&run);
        std::fs::create_dir_all(&trials).unwrap();
        let outside = dir.path().join("precious.txt");
        for f in [
            trials.join("run.slowdown.sonde"),
            trials.join("run.error-2.sonde"),
            trials.join("run-2.slowdown.sonde"),
            trials.join("run.notes.txt"),
            outside.clone(),
        ] {
            std::fs::write(f, "x").unwrap();
        }
        // the verdicts name a file elsewhere: a shared run may say anything
        let mut t = judge(&slowdown(), &[], 0, &[], 0);
        t.run = Some(outside.to_string_lossy().into_owned());
        save(&run, &[t.clone()]).unwrap();
        assert_eq!(run_path(&run, &t), None, "no path of the file's");
        t.run = Some("run.slowdown.sonde".into());
        assert_eq!(run_path(&run, &t), Some(trials.join("run.slowdown.sonde")));
        t.run = Some("../../etc/run.slowdown.sonde".into());
        assert_eq!(
            run_path(&run, &t),
            Some(trials.join("run.slowdown.sonde")),
            "a name, never a path"
        );
        remove(&run);
        assert!(outside.exists());
        assert!(!trials.join("run.slowdown.sonde").exists());
        assert!(!trials.join("run.error-2.sonde").exists());
        assert!(load(&run).is_empty());
        assert!(
            trials.join("run-2.slowdown.sonde").exists(),
            "another run's"
        );
        assert!(trials.join("run.notes.txt").exists(), "not a trial's run");
        remove(&other);
        assert!(!trials.join("run-2.slowdown.sonde").exists());
    }

    #[test]
    fn a_scenario_that_met_nothing_is_untested_and_the_choice_follows_the_clean_run() {
        let s = sonde_proxy::fault::scenario("fail-complete").unwrap();
        let clean = vec![rec(1, 0, "GET", "GetObject", "a", 200)];
        let t = judge(&s, &clean, 0, &clean, 0);
        assert_eq!(t.standing, Standing::Untested);
        // (sent by an SDK that signs again and retries a skewed clock)
        let names = |c: &[Record]| -> Vec<String> {
            let java: Vec<Record> = c
                .iter()
                .cloned()
                .map(|mut r| {
                    r.lists_mut()
                        .request_headers
                        .push(Header::new("user-agent", "aws-sdk-java/2.25.1 ua/2.0"));
                    r
                })
                .collect();
            choose(&java, "http://127.0.0.1:9000")
                .into_iter()
                .map(|s| s.name)
                .collect()
        };
        assert_eq!(names(&clean[..0]), ["slowdown", "error"]);
        // a download: its first byte may come late
        assert_eq!(
            names(&clean),
            ["slowdown", "error", "skew", "slow-first-byte"]
        );
        let writes = vec![
            rec(1, 0, "PUT", "PutObject", "a", 200),
            rec(2, 9, "POST", "CompleteMultipartUpload", "b", 200),
        ];
        assert_eq!(
            names(&writes),
            [
                "slowdown",
                "error",
                "skew",
                "lost-answer",
                "fail-complete",
                "complete-500"
            ]
        );
        // only by presigned URLs, or refused: no clock of the program's signed it
        let mut presigned = rec(1, 0, "PUT", "PutObject", "a", 200);
        presigned.lists_mut().request_headers.push(Header::new(
            "x-sonde-note",
            "presigned URL, re-signed by sonde",
        ));
        let mut refused = get(2, 5, "b", 403);
        refused
            .lists_mut()
            .response_headers
            .push(Header::new("x-sonde-proxy", "refused"));
        assert_eq!(
            names(&[presigned, refused]),
            ["slowdown", "error", "lost-answer"]
        );
        // a download large enough to cut, and a write on a condition
        let mut big = get(1, 0, "a", 200);
        big.response_bytes = Some(4096).into();
        let mut small = get(2, 5, "b", 200);
        small.response_bytes = Some(10).into();
        assert_eq!(
            names(&[small.clone()]),
            ["slowdown", "error", "skew", "slow-first-byte"]
        );
        assert_eq!(
            names(&[small, big]),
            ["slowdown", "error", "skew", "cut-body", "slow-first-byte"]
        );
        assert_eq!(
            names(&[create(1, 0, "t/_delta_log/00000000000000000001.json", 200)]),
            ["slowdown", "error", "skew", "lost-answer", "lost-race"]
        );
        // a create of a marker or a lock loses nothing to a race; an update
        // on what was read does
        assert_eq!(
            names(&[create(1, 0, "out/_SUCCESS", 200)]),
            ["slowdown", "error", "skew", "lost-answer"]
        );
        let mut swap = put(1, 0, "pointer", 200);
        swap.lists_mut()
            .request_headers
            .push(Header::new("If-Match", "\"e1\""));
        assert_eq!(
            names(&[swap]),
            ["slowdown", "error", "skew", "lost-answer", "lost-race"]
        );
        // a listing after a write it would show
        let list = |id, at, prefix: &str| {
            let mut r = rec(id, at, "GET", "ListObjectsV2", "", 200);
            r.key = None;
            r.lists_mut().query = vec![
                ("list-type".into(), "2".into()),
                ("prefix".into(), prefix.into()),
            ];
            r
        };
        assert_eq!(
            names(&[put(1, 0, "out/1", 200), list(2, 50, "out/")]),
            ["slowdown", "error", "skew", "lost-answer", "stale-list"]
        );
        // AWS S3 lists what was written: no stale listing chosen there, in
        // any partition; another store (and the demo's) still gets one
        let wrote_then_listed = [put(1, 0, "out/1", 200), list(2, 50, "out/")];
        for url in [
            "https://s3.eu-west-1.amazonaws.com",
            "https://b.s3.amazonaws.com/",
            "https://s3.cn-north-1.amazonaws.com.cn:443",
        ] {
            let chosen: Vec<String> = choose(&wrote_then_listed, url)
                .into_iter()
                .map(|s| s.name)
                .collect();
            assert!(
                !chosen.contains(&"stale-list".to_string()),
                "{url}: {chosen:?}"
            );
        }
        for url in [
            "https://minio.example.com",
            "https://amazonaws.com.evil.test",
        ] {
            assert!(
                choose(&wrote_then_listed, url)
                    .iter()
                    .any(|s| s.name == "stale-list"),
                "{url}"
            );
        }
        assert_eq!(
            names(&[put(1, 0, "out/1", 200), list(2, 50, "in/")]),
            ["slowdown", "error", "skew", "lost-answer"],
            "not a listing that would show it"
        );
        assert_eq!(
            names(&[list(1, 0, "out/"), put(2, 50, "out/1", 200)]),
            ["slowdown", "error", "skew", "lost-answer"],
            "a listing before the write"
        );
    }

    fn create(id: u64, at_ms: i64, key: &str, status: u16) -> Record {
        let mut r = put(id, at_ms, key, status);
        r.lists_mut()
            .request_headers
            .push(Header::new("If-None-Match", "*"));
        r
    }

    fn race(r: Record, store: Option<u16>) -> Record {
        let mut r = fault(r, "lost-race");
        r.status = Some(412);
        if let Some(s) = store {
            r.lists_mut()
                .response_headers
                .push(Header::new("x-sonde-store-status", s.to_string()));
        }
        r
    }

    fn lost_race_scenario() -> sonde_proxy::fault::Scenario {
        sonde_proxy::fault::scenario("lost-race").unwrap()
    }

    /// A download of `key`: bytes `first..=last` of `whole`.
    fn part(id: u64, at_ms: i64, key: &str, first: u64, last: u64, whole: u64) -> Record {
        let mut r = get(
            id,
            at_ms,
            key,
            if last + 1 - first == whole { 200 } else { 206 },
        );
        let n = last + 1 - first;
        r.response_bytes = Some(n).into();
        r.lists_mut()
            .response_headers
            .push(Header::new("content-length", n.to_string()));
        if r.status == Some(206) {
            r.lists_mut().response_headers.push(Header::new(
                "content-range",
                format!("bytes {first}-{last}/{whole}"),
            ));
        }
        r
    }

    /// The same, cut by sonde after `sent` bytes.
    fn cut(r: Record, sent: u64) -> Record {
        let mut r = fault(r, "cut-body");
        r.response_bytes = Some(sent).into();
        r.rare_mut().transport_error = Some("sonde cut the response body".into());
        r.lists_mut()
            .response_headers
            .push(Header::new(sonde_proxy::CUT_HEADER, sent.to_string()));
        r
    }

    fn cut_scenario() -> sonde_proxy::fault::Scenario {
        sonde_proxy::fault::scenario("cut-body").unwrap()
    }

    #[test]
    fn a_runs_own_name_is_taken_out_where_it_is_a_whole_word() {
        assert_eq!(unplace("etl-clean/state", "clean"), "etl-{trial}/state");
        assert_eq!(unplace("clean", "clean"), "{trial}");
        assert_eq!(unplace("a/clean/b/clean", "clean"), "a/{trial}/b/{trial}");
        assert_eq!(
            unplace("run_lost-answer.json", "lost-answer"),
            "run_{trial}.json"
        );
        // inside another word it is that word's
        assert_eq!(unplace("cleaned/x", "clean"), "cleaned/x");
        assert_eq!(unplace("errors/x", "error"), "errors/x");
        assert_eq!(unplace("unclean", "clean"), "unclean");
        assert_eq!(unplace("cleanclean", "clean"), "cleanclean");
        assert_eq!(unplace("x", ""), "x");
    }

    #[test]
    fn with_the_runs_name_in_its_key_a_program_that_never_retries_still_broke() {
        // the docs' own form: s3://scratch/etl-{trial}/. It writes `state`
        // twice and swallows errors: its second write is not the retry of
        // the first, whatever the key is called in each run
        let clean = vec![
            put(1, 0, "etl-clean/state", 200),
            put(2, 205, "etl-clean/state", 200),
        ];
        let run = vec![
            fault(put(1, 0, "etl-slowdown/state", 503), "slowdown"),
            put(2, 205, "etl-slowdown/state", 200),
        ];
        let t = judge(&slowdown(), &clean, 0, &run, 0);
        assert_eq!(
            (t.faults, t.retried, t.dropped_writes),
            (1, 0, 1),
            "{}",
            t.line()
        );
        assert_eq!(t.backoff_ms, None, "its own sleep is no backoff");
        assert_eq!(t.standing, Standing::Broke);
        // and one that retries survived
        let run = vec![
            fault(put(1, 0, "etl-slowdown/state", 503), "slowdown"),
            put(2, 25, "etl-slowdown/state", 200),
            put(3, 230, "etl-slowdown/state", 200),
        ];
        let t = judge(&slowdown(), &clean, 0, &run, 0);
        assert_eq!(
            (t.retried, t.standing),
            (1, Standing::Survived),
            "{}",
            t.line()
        );
        // the name in a listing's prefix and in a batch's body
        let list = |id, at, prefix: &str, status| {
            let mut r = rec(id, at, "GET", "ListObjectsV2", "", status);
            r.key = None;
            r.lists_mut().query = vec![("prefix".into(), prefix.into())];
            r
        };
        let batch = |id, at, run: &str, status| {
            let mut r = rec(id, at, "POST", "DeleteObjects", "", status);
            r.key = None;
            let body = format!("<Delete><Object><Key>etl-{run}/a</Key></Object></Delete>");
            r.lists_mut().request_headers.push(Header::new(
                sonde_proxy::fault::BODY_HASH_HEADER,
                sonde_proxy::fault::body_hash(body.as_bytes()),
            ));
            r.rare_mut().request_body = Some(body);
            r
        };
        let clean = vec![
            list(1, 0, "etl-clean/", 200),
            list(2, 100, "etl-clean/", 200),
            batch(3, 200, "clean", 200),
            batch(4, 300, "clean", 200),
        ];
        let run = vec![
            fault(list(1, 0, "etl-slowdown/", 503), "slowdown"),
            list(2, 100, "etl-slowdown/", 200),
            fault(batch(3, 200, "slowdown", 503), "slowdown"),
            batch(4, 300, "slowdown", 200),
        ];
        let t = judge(&slowdown(), &clean, 0, &run, 0);
        assert_eq!(
            (t.faults, t.retried, t.dropped_writes),
            (2, 0, 1),
            "{}",
            t.line()
        );
        assert_eq!(t.read_again, 1, "the listing is asked for twice anyway");
    }

    #[test]
    fn a_key_that_holds_the_scenarios_word_by_itself_is_matched_as_written() {
        let error = sonde_proxy::fault::scenario("error").unwrap();
        // `error/log` is the program's own key in both runs
        let clean = vec![put(1, 0, "error/log", 200), put(2, 200, "error/log", 200)];
        let run = vec![
            fault(put(1, 0, "error/log", 500), "error"),
            put(2, 200, "error/log", 200),
        ];
        let t = judge(&error, &clean, 0, &run, 0);
        assert_eq!((t.retried, t.dropped_writes), (0, 1), "{}", t.line());
        // and `clean/x` is in the trial what it was in the clean run
        let clean = vec![put(1, 0, "clean/x", 200), put(2, 200, "clean/x", 200)];
        let run = vec![
            fault(put(1, 0, "clean/x", 503), "slowdown"),
            put(2, 200, "clean/x", 200),
        ];
        let t = judge(&slowdown(), &clean, 0, &run, 0);
        assert_eq!((t.retried, t.dropped_writes), (0, 1), "{}", t.line());
        // `errors/x` is never touched
        let clean = vec![put(1, 0, "errors/x", 200)];
        let run = vec![
            fault(put(1, 0, "errors/x", 500), "error"),
            put(2, 30, "errors/x", 200),
        ];
        assert_eq!(judge(&error, &clean, 0, &run, 0).retried, 1);
    }

    #[test]
    fn a_place_fits_only_where_the_scenarios_name_stands_for_the_clean_runs() {
        assert!(fits("etl-slowdown/state", "etl-clean/state", "slowdown"));
        // the program's own `clean` is its own in both runs
        assert!(fits(
            "etl-slowdown/clean/state",
            "etl-clean/clean/state",
            "slowdown"
        ));
        assert!(fits(
            "etl-error/error.json",
            "etl-clean/error.json",
            "error"
        ));
        assert!(fits("clean/x", "clean/x", "slowdown"));
        assert!(!fits("etl-slowdown/state", "etl-clean/raw", "slowdown"));
        assert!(!fits("etl-clean/state", "etl-slowdown/state", "slowdown"));
        // a whole word only, on each side
        assert!(!fits("etl-slowdowns/x", "etl-cleans/x", "slowdown"));
        assert!(!fits("error/clean", "clean/error", "error"));
        // a name that holds the other: the first reading that fits wins
        assert!(fits("clean-up/clean-up", "clean/clean-up", "clean-up"));
        assert!(!fits("x", "y", ""));
    }

    #[test]
    fn the_clean_runs_name_or_the_scenarios_elsewhere_in_a_placed_key_still_matches() {
        // a program that writes its state twice and swallows errors: broke,
        // whatever other word of the two runs' names the key holds; the same
        // program retrying survived
        let error = sonde_proxy::fault::scenario("error").unwrap();
        for (scenario, clean_key, trial_key) in [
            (
                slowdown(),
                "etl-clean/clean/state",
                "etl-slowdown/clean/state",
            ),
            (
                slowdown(),
                "etl-clean/clean-state",
                "etl-slowdown/clean-state",
            ),
            (slowdown(), "clean/etl-clean/x", "clean/etl-slowdown/x"),
            (
                error.clone(),
                "etl-clean/error.json",
                "etl-error/error.json",
            ),
            (error.clone(), "error/etl-clean", "error/etl-error"),
        ] {
            let failed = |r: Record| fault(r, &scenario.name);
            let clean = vec![put(1, 0, clean_key, 200), put(2, 205, clean_key, 200)];
            let run = vec![
                failed(put(1, 0, trial_key, 503)),
                put(2, 205, trial_key, 200),
            ];
            let t = judge(&scenario, &clean, 0, &run, 0);
            assert_eq!(
                (t.retried, t.dropped_writes, t.standing),
                (0, 1, Standing::Broke),
                "{trial_key}: {}",
                t.line()
            );
            let run = vec![
                failed(put(1, 0, trial_key, 503)),
                put(2, 25, trial_key, 200),
                put(3, 230, trial_key, 200),
            ];
            let t = judge(&scenario, &clean, 0, &run, 0);
            assert_eq!(
                (t.retried, t.standing),
                (1, Standing::Survived),
                "{trial_key}: {}",
                t.line()
            );
        }
        // a body cut short under a key with `clean` in it: the program's own
        // second read is not the read of the whole again
        let clean = vec![
            part(1, 0, "etl-clean/clean/big", 0, 999, 1000),
            part(2, 300, "etl-clean/clean/big", 0, 999, 1000),
        ];
        let run = vec![
            cut(part(1, 0, "etl-cut-body/clean/big", 0, 999, 1000), 500),
            part(2, 300, "etl-cut-body/clean/big", 0, 999, 1000),
        ];
        let t = judge(&cut_scenario(), &clean, 0, &run, 0);
        assert_eq!((t.reread, t.standing), (0, Standing::Broke), "{}", t.line());
        let run = vec![
            cut(part(1, 0, "etl-cut-body/clean/big", 0, 999, 1000), 500),
            part(2, 20, "etl-cut-body/clean/big", 500, 999, 1000),
            part(3, 300, "etl-cut-body/clean/big", 0, 999, 1000),
        ];
        let t = judge(&cut_scenario(), &clean, 0, &run, 0);
        assert_eq!(
            (t.retried, t.standing),
            (1, Standing::Survived),
            "{}",
            t.line()
        );
        // two keys the clean run tells apart by the program's own word and
        // by its place are told apart in the trial too
        let clean = vec![put(1, 0, "clean/clean", 200), put(2, 10, "clean/x", 200)];
        let run = vec![
            fault(put(1, 0, "slowdown/clean", 503), "slowdown"),
            put(2, 10, "clean/x", 200),
        ];
        let t = judge(&slowdown(), &clean, 0, &run, 0);
        assert_eq!((t.dropped_writes, t.standing), (1, Standing::Broke));
    }

    #[test]
    fn a_400_request_timeout_is_owed_a_retry_as_episodes_and_signals_read_it() {
        let timeout =
            sonde_proxy::fault::project_scenario("timeout", "400 RequestTimeout", &[], "", None)
                .unwrap();
        let failed = |r: Record| {
            let mut r = fault(r, "timeout");
            r.rare_mut().error_body =
                Some("RequestTimeout: sonde answered in the store's place".into());
            r
        };
        let clean = vec![put(1, 0, "a", 200)];
        // dropped, and it said all was well
        let run = vec![failed(put(1, 0, "a", 400))];
        let t = judge(&timeout, &clean, 0, &run, 0);
        assert_eq!(t.not_retryable, 0, "{}", t.line());
        assert_eq!((t.dropped_writes, t.standing), (1, Standing::Broke));
        // sent again: survived
        let run = vec![failed(put(1, 0, "a", 400)), put(2, 30, "a", 200)];
        let t = judge(&timeout, &clean, 0, &run, 0);
        assert_eq!((t.retried, t.standing), (1, Standing::Survived));
        // the store's own 400 RequestTimeout is no answer either: the clean
        // run that got only that never got one
        let mut own = put(1, 0, "a", 400);
        own.rare_mut().error_body = Some("<Error><Code>RequestTimeout</Code></Error>".into());
        assert!(crate::episode::retryable(&own) && !answered(&own));
        // the same function: a 404 is an answer, a 403 RequestTimeTooSkewed is not
        let mut skewed = put(1, 0, "a", 403);
        skewed.rare_mut().error_body =
            Some("<Error><Code>RequestTimeTooSkewed</Code></Error>".into());
        assert!(crate::episode::retryable(&skewed));
        assert!(!crate::episode::retryable(&put(1, 0, "a", 404)));
        // a code sonde did not answer is read only from the error document
        let mut said = put(1, 0, "a", 400);
        said.rare_mut().error_body = Some("SlowDown: as a program's own words".into());
        assert!(!crate::episode::retryable(&said));
    }

    #[test]
    fn a_marker_created_if_absent_that_takes_a_412_as_made_survives() {
        // `_SUCCESS` with If-None-Match: *: sonde said 412 in the store's
        // place. The program takes that as "it is there", as it would
        // against a writer that won
        let clean = vec![
            put(1, 0, "out/part-0", 200),
            create(2, 10, "out/_SUCCESS", 200),
        ];
        let run = vec![
            put(1, 0, "out/part-0", 200),
            race(create(2, 10, "out/_SUCCESS", 412), None),
        ];
        let t = judge(&lost_race_scenario(), &clean, 0, &run, 0);
        assert_eq!(t.standing, Standing::Survived, "{}", t.line());
        assert_eq!((t.races, t.yielded, t.not_retryable), (1, 1, 1));
        assert_eq!(
            t.line(),
            "1 fault, none a retry is owed for · 1 create answered 412 and taken as made, as against a writer that won (none did: sonde sent no write on, and the key is in no store)"
        );
        // a lock asked for again and had: a retry, not a key taken as made
        let mut again = run.clone();
        again.push(create(3, 40, "out/_SUCCESS", 200));
        let t = judge(&lost_race_scenario(), &clean, 0, &again, 0);
        assert_eq!(
            (t.standing, t.yielded, t.retried),
            (Standing::Survived, 0, 1),
            "{}",
            t.line()
        );
        // and one that says it failed, though the key is there: its exit
        let t = judge(&lost_race_scenario(), &clean, 0, &run, 1);
        assert_eq!(t.standing, Standing::Broke);
        // one that writes the marker over without its condition would have
        // written over another writer's
        let mut over = run.clone();
        over.push(put(3, 30, "out/_SUCCESS", 200));
        let t = judge(&lost_race_scenario(), &clean, 0, &over, 0);
        assert_eq!(
            (t.yielded, t.standing),
            (0, Standing::Broke),
            "{}",
            t.line()
        );
    }

    #[test]
    fn a_delete_refused_on_a_lost_race_leaves_the_object_standing() {
        let delete = |id, at_ms, status| {
            let mut r = rec(id, at_ms, "DELETE", "DeleteObject", "out/a", status);
            r.lists_mut()
                .request_headers
                .push(Header::new("If-Match", "\"e1\""));
            r
        };
        let refused = race(delete(2, 10, 412), None);
        assert!(lost_race(&refused) && !left_made(&refused));
        // a write so refused is taken as made, as before
        let mut write = race(put(2, 10, "out/b", 412), None);
        write
            .lists_mut()
            .request_headers
            .push(Header::new("If-Match", "\"e1\""));
        assert!(left_made(&write));
        // the clean run's object stands in the run: none of it is absent
        let names = ["lost-race", CLEAN];
        let clean = crate::left::left(&[put(1, 0, "out/a", 200)], &names);
        let run = [put(1, 0, "out/a", 200), refused];
        assert_eq!(
            crate::left::left_where(&run, &names, left_made).against(&clean),
            None
        );
    }

    fn skew() -> sonde_proxy::fault::Scenario {
        sonde_proxy::fault::scenario("skew").unwrap()
    }

    fn skewed(r: Record) -> Record {
        let mut r = fault(r, "skew");
        r.status = Some(403);
        r.rare_mut().error_body = Some(
            "RequestTimeTooSkewed: sonde answered in the store's place (scenario skew)".into(),
        );
        r
    }

    #[test]
    fn a_skewed_clock_is_owed_a_retry_signed_again() {
        let clean = vec![put(1, 0, "a", 200), get(2, 10, "a", 200)];
        let run = vec![
            skewed(put(1, 0, "a", 403)),
            put(2, 30, "a", 200),
            skewed(get(3, 40, "a", 403)),
            get(4, 70, "a", 200),
        ];
        let t = judge(&skew(), &clean, 0, &run, 0);
        assert_eq!((t.faults, t.retried, t.not_retryable), (2, 2, 0));
        assert_eq!(t.standing, Standing::Survived, "{}", t.line());
        // a 403 taken as the answer: the write dropped, and it said all was well
        let t = judge(&skew(), &clean, 0, &run[..1], 0);
        assert_eq!((t.dropped_writes, t.standing), (1, Standing::Broke));
        assert_eq!(t.advice().unwrap().key, "trial.advice.skew");
        let o = &findings(std::slice::from_ref(&t))[0];
        assert!(o.fixes[0].code.starts_with(
            "# a 403 RequestTimeTooSkewed is owed a retry signed again by the clock the answer's Date gives (the AWS SDKs for Java and JavaScript do this; boto3 does not); and keep the machine's clock in time"
        ), "{}", o.fixes[0].code);
        // botocore signs again by the machine's clock: its retries are no fix
        assert!(!o.fixes[0].code.contains("retries"), "{}", o.fixes[0].code);
    }

    #[test]
    fn a_completion_answered_500_is_retried_or_looked_for_and_never_uploaded_again() {
        let s = sonde_proxy::fault::scenario("complete-500").unwrap();
        let upload = |id, at| {
            let mut r = rec(id, at, "POST", "CreateMultipartUpload", "big", 200);
            r.lists_mut().query = vec![("uploads".into(), "".into())];
            r
        };
        let part = |id, at, upload: &str| {
            let mut r = rec(id, at, "PUT", "UploadPart", "big", 200);
            r.lists_mut().query = vec![
                ("partNumber".into(), "1".into()),
                ("uploadId".into(), upload.into()),
            ];
            r
        };
        let complete = |id, at, status, upload: &str| {
            let mut r = rec(id, at, "POST", "CompleteMultipartUpload", "big", status);
            r.lists_mut().query = vec![("uploadId".into(), upload.into())];
            r
        };
        let head = |id, at, status| rec(id, at, "HEAD", "HeadObject", "big", status);
        let clean = vec![upload(1, 0), part(2, 10, "u"), complete(3, 20, 200, "u")];
        let lost = || lost(complete(3, 20, 500, "u"), 200);
        // retried, and the store had completed it: 404 NoSuchUpload, taken
        // for the success it is
        let mut gone = complete(4, 60, 404, "u");
        gone.rare_mut().error_body = Some("<Error><Code>NoSuchUpload</Code></Error>".into());
        let run = vec![upload(1, 0), part(2, 10, "u"), lost(), gone.clone()];
        let t = judge(&s, &clean, 0, &run, 0);
        assert_eq!(t.standing, Standing::Survived, "{}", t.line());
        // the same, told as a failure while the object is there
        let t = judge(&s, &clean, 0, &run, 1);
        assert_eq!(t.standing, Standing::Broke);
        assert!(
            t.reasons()[1].contains("the upload had completed"),
            "{:?}",
            t.reasons()
        );
        // not retried, but looked for: the object is there
        let run = vec![upload(1, 0), part(2, 10, "u"), lost(), head(4, 60, 200)];
        let t = judge(&s, &clean, 0, &run, 0);
        assert_eq!((t.checked, t.dropped_writes), (1, 0), "{}", t.line());
        assert_eq!(t.standing, Standing::Survived, "{}", t.line());
        assert_eq!(
            t.line(),
            "1 fault, 0 retried · 1 lost answer not sent again but read back: the store has it · 1.3× the requests"
        );
        // a look the clean run takes too is no look at what was lost
        let mut looks = clean.clone();
        looks.push(head(4, 60, 200));
        let t = judge(&s, &looks, 0, &run, 0);
        assert_eq!(
            (t.checked, t.standing),
            (0, Standing::Broke),
            "{}",
            t.line()
        );
        // neither: told it failed, said all was well
        let t = judge(&s, &clean, 0, &run[..3], 0);
        assert_eq!((t.lost_writes, t.standing), (1, Standing::Broke));
        // uploaded again from its first part: the store has it twice over
        let run = vec![
            upload(1, 0),
            part(2, 10, "u"),
            lost(),
            upload(4, 60),
            part(5, 70, "u2"),
            complete(6, 80, 200, "u2"),
        ];
        let t = judge(&s, &clean, 0, &run, 0);
        assert_eq!(
            (t.reuploaded, t.standing),
            (1, Standing::Degraded),
            "{}",
            t.line()
        );
        assert_eq!(
            t.reasons(),
            [
                "1 upload made again from its first part though the store had completed it: every part sent twice"
            ]
        );
    }

    fn stall_scenario() -> sonde_proxy::fault::Scenario {
        sonde_proxy::fault::scenario("slow-first-byte").unwrap()
    }

    /// A download a stall held: answered after it, or given up on.
    fn held(mut r: Record, waited: bool) -> Record {
        r.rare_mut().injected = Some("slow-first-byte".into());
        if waited {
            r.latency_ms = 10_005.0;
        } else {
            r.latency_ms = 2_000.0;
            r.status = None;
            r.rare_mut().transport_error = Some("the program stopped waiting".into());
            r.lists_mut()
                .response_headers
                .push(Header::new("x-sonde-fault", "slow-first-byte"));
            r.lists_mut()
                .response_headers
                .push(Header::new(sonde_proxy::fault::GIVEN_UP_HEADER, "1"));
        }
        r
    }

    #[test]
    fn a_stalled_first_byte_is_cut_short_and_sent_again_or_waited_out() {
        let clean = vec![get(1, 0, "a", 200), put(2, 10, "b", 200)];
        // its timeout cut the stall short and it asked again
        let run = vec![
            held(get(1, 0, "a", 200), false),
            get(2, 2_100, "a", 200),
            put(3, 2_200, "b", 200),
        ];
        let t = judge(&stall_scenario(), &clean, 0, &run, 0);
        assert_eq!(t.standing, Standing::Survived, "{}", t.line());
        assert_eq!((t.held, t.waited, t.retried), (1, 0, 1));
        assert!(
            t.line()
                .contains("1 held before its first byte: 1 cut short and sent again"),
            "{}",
            t.line()
        );
        // it sat the stall out
        let run = vec![held(get(1, 0, "a", 200), true), put(2, 10_010, "b", 200)];
        let t = judge(&stall_scenario(), &clean, 0, &run, 0);
        assert_eq!((t.held, t.waited), (1, 1));
        assert_eq!(t.line(), "1 delayed · took 10.0 s (the clean run 15 ms)");
        let o = &findings(std::slice::from_ref(&t))[0];
        assert_eq!(
            o.text,
            "degraded under slow-first-byte: waited out 1 stall of 10.0 s before the first byte: no timeout cut it short (at GetObject b/a)"
        );
        assert_eq!(o.level, "info");
        // each read's timeout, well under the stall (not the whole
        // download's, which a large one takes longer than)
        let java = o.fixes.iter().find(|f| f.sdk == "java").unwrap();
        assert!(
            java.code.contains("socketTimeout(Duration.ofSeconds(2))"),
            "{}",
            java.code
        );
        let py = o.fixes.iter().find(|f| f.sdk == "python").unwrap();
        assert!(
            py.code.contains("s3 = boto3.client(") && py.code.contains("read_timeout=2,"),
            "{}",
            py.code
        );
        // (@smithy/node-http-handler 4's requestTimeout only warns)
        let js = o.fixes.iter().find(|f| f.sdk == "js").unwrap();
        assert!(js.code.contains("socketTimeout: 2000"), "{}", js.code);
        let go = o.fixes.iter().find(|f| f.sdk == "go").unwrap();
        assert!(
            go.code.contains("ResponseHeaderTimeout = 2 * time.Second"),
            "{}",
            go.code
        );
        assert_eq!(t.standing, Standing::Degraded);
        assert_eq!(
            t.reasons(),
            ["waited out 1 stall of 10.0 s before the first byte: no timeout cut it short"]
        );
        assert_eq!(t.at().as_ref().unwrap().kind, "GetObject");
        assert_eq!(t.advice().as_ref().unwrap().key, "trial.advice.timeout");
        // given up on, as another attempt began while it was held (a proxy
        // that saw the close only when it answered)
        let run = vec![
            held(get(1, 0, "a", 200), true),
            get(2, 2_000, "a", 200),
            put(3, 2_100, "b", 200),
        ];
        let t = judge(&stall_scenario(), &clean, 0, &run, 0);
        assert_eq!((t.held, t.waited, t.standing), (1, 0, Standing::Survived));
        // given up on and never asked again: a read given up
        let run = vec![held(get(1, 0, "a", 200), false), put(2, 2_100, "b", 200)];
        let t = judge(&stall_scenario(), &clean, 0, &run, 0);
        assert_eq!((t.dropped_reads, t.standing), (1, Standing::Degraded));
        // a delay under a stall only slows: `slow` is not held to it
        let slow = sonde_proxy::fault::scenario("slow").unwrap();
        let mut late = get(1, 0, "a", 200);
        late.rare_mut().injected = Some("slow".into());
        late.latency_ms = 305.0;
        let t = judge(&slow, &clean[..1], 0, &[late], 0);
        assert_eq!((t.held, t.standing), (0, Standing::Survived));
    }

    fn stale_scenario() -> sonde_proxy::fault::Scenario {
        sonde_proxy::fault::scenario("stale-list").unwrap()
    }

    fn listing(id: u64, at_ms: i64, prefix: &str, hidden: &[&str]) -> Record {
        let mut r = rec(id, at_ms, "GET", "ListObjectsV2", "", 200);
        r.key = None;
        r.lists_mut().query = vec![
            ("list-type".into(), "2".into()),
            ("prefix".into(), prefix.into()),
        ];
        if !hidden.is_empty() {
            r.rare_mut().injected = Some("stale-list".into());
            r.lists_mut()
                .response_headers
                .push(Header::new("x-sonde-fault", "stale-list"));
            for k in hidden {
                r.lists_mut()
                    .response_headers
                    .push(Header::new(sonde_proxy::fault::HIDDEN_HEADER, *k));
            }
        }
        r
    }

    #[test]
    fn a_listing_that_does_not_show_a_write_yet_is_listed_again_or_gone_on_without() {
        // writes its parts, lists them and reads each it finds
        let clean = vec![
            put(1, 0, "etl-clean/out/1", 200),
            put(2, 10, "etl-clean/out/2", 200),
            listing(3, 20, "etl-clean/out/", &[]),
            get(4, 30, "etl-clean/out/1", 200),
            get(5, 40, "etl-clean/out/2", 200),
        ];
        let run = |rest: Vec<Record>| {
            let mut all = vec![
                put(1, 0, "etl-stale-list/out/1", 200),
                put(2, 10, "etl-stale-list/out/2", 200),
                listing(3, 20, "etl-stale-list/out/", &["etl-stale-list/out/2"]),
            ];
            all.extend(rest);
            all
        };
        // it read only what it was shown, and went on without the rest
        let t = judge(
            &stale_scenario(),
            &clean,
            0,
            &run(vec![get(4, 30, "etl-stale-list/out/1", 200)]),
            0,
        );
        assert_eq!((t.stale, t.missed), (1, 1), "{}", t.line());
        assert_eq!(t.standing, Standing::Broke);
        assert_eq!(
            t.reasons(),
            [
                "1 key this run wrote and a listing left out was never read as the clean run read it: the program went on without it"
            ]
        );
        assert_eq!(t.at().as_ref().unwrap().kind, "ListObjectsV2");
        assert_eq!(t.advice().as_ref().unwrap().key, "trial.advice.list");
        // it listed again and read both
        let t = judge(
            &stale_scenario(),
            &clean,
            0,
            &run(vec![
                listing(4, 25, "etl-stale-list/out/", &[]),
                get(5, 30, "etl-stale-list/out/1", 200),
                get(6, 40, "etl-stale-list/out/2", 200),
            ]),
            0,
        );
        assert_eq!((t.relisted, t.missed), (1, 0));
        assert_eq!(t.standing, Standing::Survived, "{}", t.line());
        assert!(
            t.line()
                .starts_with("1 key this run wrote left out of a listing: 1 listed again"),
            "{}",
            t.line()
        );
        // it took the key for missing and wrote it again
        let t = judge(
            &stale_scenario(),
            &clean,
            0,
            &run(vec![
                put(4, 25, "etl-stale-list/out/2", 200),
                get(5, 30, "etl-stale-list/out/1", 200),
                get(6, 40, "etl-stale-list/out/2", 200),
            ]),
            0,
        );
        assert_eq!(
            (t.rewrote, t.standing),
            (1, Standing::Degraded),
            "{}",
            t.line()
        );
        // a listing nothing after it turned on: no verdict to give
        let clean = vec![put(1, 0, "out/1", 200), listing(2, 20, "out/", &[])];
        let run = vec![put(1, 0, "out/1", 200), listing(2, 20, "out/", &["out/1"])];
        let t = judge(&stale_scenario(), &clean, 0, &run, 0);
        assert_eq!(t.standing, Standing::Untested, "{}", t.line());
        assert!(t.reasons()[0].starts_with("a listing left out 1 key this run wrote"));
    }

    #[test]
    fn an_object_that_comes_late_is_read_passed_over_shown_or_the_next_runs() {
        let late = sonde_proxy::fault::scenario("late-object").unwrap();
        let from = |mut r: Record, after: &str| {
            let q = &mut r.lists_mut().query;
            q.push(("start-after".into(), after.into()));
            r
        };
        let clean = vec![
            listing(1, 0, "in/", &[]),
            get(2, 10, "in/1", 200),
            get(3, 20, "in/2", 200),
            from(listing(4, 30, "in/", &[]), "in/2"),
        ];
        let judged = |rest: Vec<Record>| {
            let mut all = vec![listing(1, 0, "in/", &["in/1"]), get(2, 10, "in/2", 200)];
            all.extend(rest);
            let t = judge(&late, &clean, 0, &all, 0);
            let why = t.reasons().first().cloned().unwrap_or_default();
            assert_eq!((t.stale, t.late), (0, 1), "{}", t.line());
            (t.standing, t.missed, why, t.advice().map(|a| a.key.clone()))
        };
        // its next listing goes on from past it
        let (standing, missed, why, advice) =
            judged(vec![from(listing(3, 30, "in/", &[]), "in/2")]);
        assert_eq!((standing, missed), (Standing::Broke, 1));
        assert!(why.contains("go on from a key past"), "{why}");
        assert_eq!(advice.as_deref(), Some("trial.advice.late"));
        // listed whole again and read
        let read = vec![listing(3, 30, "in/", &[]), get(4, 40, "in/1", 200)];
        assert_eq!(judged(read).0, Standing::Survived);
        // shown and left; and listed the once
        assert_eq!(
            judged(vec![listing(3, 30, "in/", &[])]).0,
            Standing::Unclear
        );
        let (standing, _, why, _) = judged(vec![]);
        assert_eq!(standing, Standing::Untested);
        assert!(why.contains("lists each place once"), "{why}");
    }

    #[test]
    fn what_the_clean_run_itself_failed_is_not_owed() {
        // a store without DeleteObjects answers 501, clean run and trial
        let batch = |id, at, status| {
            let mut r = rec(id, at, "POST", "DeleteObjects", "", status);
            r.key = None;
            r.rare_mut().request_body = Some("<Delete/>".into());
            r
        };
        let clean = vec![put(1, 0, "a", 200), batch(2, 10, 501)];
        let run = vec![
            fault(put(1, 0, "a", 503), "slowdown"),
            put(2, 30, "a", 200),
            fault(batch(3, 40, 503), "slowdown"),
            batch(4, 70, 501),
        ];
        let t = judge(&slowdown(), &clean, 0, &run, 0);
        assert_eq!(t.standing, Standing::Survived, "{}", t.line());
        assert_eq!((t.faults, t.retried, t.dropped_writes), (2, 2, 0));
        // the SDK does not send a 501 again (nor did it in the clean run):
        // a failure that was the last word is not owed either
        let run = vec![
            fault(put(1, 0, "a", 503), "slowdown"),
            put(2, 30, "a", 200),
            fault(batch(3, 40, 503), "slowdown"),
        ];
        let clean_failed = vec![put(1, 0, "a", 200), batch(2, 10, 503)];
        let t = judge(&slowdown(), &clean_failed, 0, &run, 0);
        assert_eq!((t.not_retryable, t.dropped_writes), (1, 0), "{}", t.line());
        assert_eq!(t.standing, Standing::Survived);
        // a 501 sonde answers is no more owed a retry than a 404
        let s = sonde_proxy::fault::Scenario {
            name: "no".into(),
            about: String::new(),
            rules: Vec::new(),
        };
        let run = vec![fault(put(1, 0, "a", 501), "no")];
        let t = judge(&s, &clean, 0, &run, 0);
        assert_eq!((t.not_retryable, t.dropped_writes), (1, 0));
        // and a 408 is
        let run = vec![fault(put(1, 0, "a", 408), "no")];
        assert_eq!(judge(&s, &clean, 0, &run, 0).dropped_writes, 1);
    }

    #[test]
    fn a_wait_is_measured_within_one_sender() {
        // sixteen threads write one key at once: the write after the failed
        // one is another thread's, 4 ms on, not its retry 900 ms later
        let clean: Vec<Record> = (0..4).map(|i| put(i + 1, i as i64 * 2, "k", 200)).collect();
        let run = vec![
            fault(put(1, 0, "k", 503), "slowdown"),
            put(2, 2, "k", 200),
            put(3, 4, "k", 200),
            put(4, 6, "k", 200),
            put(5, 900, "k", 200),
        ];
        let t = judge(&slowdown(), &clean, 0, &run, 0);
        assert_eq!((t.retried, t.standing), (1, Standing::Survived));
        assert_eq!(t.backoff_ms, None, "{}", t.line());
        assert_eq!(t.line(), "1 fault, retried · 1.2× the requests");
        // two places in the code that write one key, one after the other
        let from = |mut r: Record, place: &str| {
            r.lists_mut()
                .request_headers
                .push(Header::new(sonde_proxy::callers::CALLER_HEADER, place));
            r
        };
        let clean = vec![put(1, 0, "k", 200), put(2, 100, "k", 200)];
        let run = vec![
            from(fault(put(1, 0, "k", 503), "slowdown"), "a.py:1 in f"),
            from(put(2, 100, "k", 200), "a.py:9 in g"),
            from(put(3, 400, "k", 200), "a.py:1 in f"),
        ];
        let t = judge(&slowdown(), &clean, 0, &run, 0);
        assert_eq!((t.retried, t.backoff_ms), (1, None));
    }

    #[test]
    fn jitter_is_not_read_from_waits_too_short_to_be_the_programs() {
        // a fixed 10 ms backoff, as the machine timed it
        let waits = [9, 12, 10, 14, 10];
        let (mut clean, mut run) = (Vec::new(), Vec::new());
        for (k, w) in waits.iter().enumerate() {
            let key = format!("k{k}");
            clean.push(put(k as u64, 0, &key, 200));
            run.push(fault(put(100 + k as u64, 0, &key, 503), "slowdown"));
            run.push(put(200 + k as u64, 5 + w, &key, 200));
        }
        let t = judge(&slowdown(), &clean, 0, &run, 0);
        assert_eq!((t.jitter, t.jitter_too_short), (None, true));
        assert_eq!(
            t.line(),
            "5 faults, all retried · after 9.0 ms to 14 ms (too short to tell jitter) · 2.0× the requests"
        );
    }

    #[test]
    fn a_delete_made_twice_and_a_create_the_store_was_asked_not_to_repeat_are_not_written_twice() {
        let s = sonde_proxy::fault::scenario("lost-answer").unwrap();
        let del = |id, at, status| rec(id, at, "DELETE", "DeleteObject", "a", status);
        let clean = vec![
            del(1, 0, 204),
            create(2, 10, "lock", 200),
            put(3, 20, "b", 200),
        ];
        let run = vec![
            lost(del(1, 0, 500), 204),
            del(2, 30, 204),
            lost(create(3, 40, "lock", 500), 200),
            // (a store that ignores the condition makes it again)
            create(4, 70, "lock", 200),
            lost(put(5, 80, "b", 500), 200),
            put(6, 110, "b", 200),
        ];
        let t = judge(&s, &clean, 0, &run, 0);
        assert_eq!((t.retried, t.wrote_twice), (3, 1), "{}", t.line());
    }

    #[test]
    fn a_body_cut_short_is_made_good_by_a_read_from_the_cut_on_or_of_the_whole() {
        let clean = vec![part(1, 0, "big", 0, 999, 1000)];
        // resumed: bytes 500 to the end
        let run = vec![
            cut(part(1, 0, "big", 0, 999, 1000), 500),
            part(2, 30, "big", 500, 999, 1000),
        ];
        let t = judge(&cut_scenario(), &clean, 0, &run, 0);
        assert_eq!(t.standing, Standing::Survived, "{}", t.line());
        assert_eq!(
            (t.faults, t.retried, t.cut, t.resumed, t.reread),
            (1, 1, 1, 1, 0)
        );
        assert_eq!(
            t.line(),
            "1 fault, retried · 1 body cut: 1 resumed from the cut · after 25 ms · 2.0× the requests"
        );
        // read again whole
        let run = vec![
            cut(part(1, 0, "big", 0, 999, 1000), 500),
            part(2, 30, "big", 0, 999, 1000),
        ];
        let t = judge(&cut_scenario(), &clean, 0, &run, 0);
        assert_eq!(
            (t.standing, t.resumed, t.reread),
            (Standing::Survived, 0, 1)
        );
        // resumed in two pieces
        let run = vec![
            cut(part(1, 0, "big", 0, 999, 1000), 500),
            part(2, 30, "big", 500, 699, 1000),
            part(3, 60, "big", 700, 999, 1000),
        ];
        assert_eq!(judge(&cut_scenario(), &clean, 0, &run, 0).resumed, 1);
    }

    #[test]
    fn half_a_body_taken_as_the_whole_is_broke_and_so_is_a_hole() {
        let clean = vec![part(1, 0, "big", 0, 999, 1000), put(2, 50, "out", 200)];
        // it wrote its output from the half, and exited as the clean run did
        let run = vec![
            cut(part(1, 0, "big", 0, 999, 1000), 500),
            put(2, 50, "out", 200),
        ];
        let t = judge(&cut_scenario(), &clean, 0, &run, 0);
        assert_eq!(t.standing, Standing::Broke);
        assert_eq!((t.faults, t.retried, t.dropped_reads), (1, 0, 1));
        assert_eq!(t.line(), "1 fault, 0 retried");
        let o = &findings(std::slice::from_ref(&t))[0];
        assert_eq!(
            o.text,
            "broke under cut-body: 1 download cut short and the rest never read: the half was taken as the whole (exit 0, as the clean run) (at GetObject b/big)"
        );
        let py = o.fixes.iter().find(|f| f.sdk == "python").unwrap();
        // botocore raises as it reads a body cut short: caught, and the rest read
        assert!(
            py.code
                .contains("except (IncompleteReadError, ResponseStreamingError)")
                && py.code.contains("Range=f\"bytes={len(body)}-\""),
            "{}",
            py.code
        );
        let w = t.at().unwrap();
        assert_eq!((w.kind.as_str(), w.key.as_str()), ("GetObject", "b/big"));
        // it saw the short body and failed: broke by its exit, not by the half
        let t = judge(&cut_scenario(), &clean, 0, &run[..1], 1);
        assert_eq!(t.standing, Standing::Broke);
        assert!(
            t.reasons()
                .contains(&"1 download cut short and the rest never read".to_string())
                && t.reasons()
                    .contains(&"exited 1 (the clean run exited 0)".to_string()),
            "{:?}",
            t.reasons()
        );
        // resumed from past the cut: bytes 500 to 599 are missing
        let run = vec![
            cut(part(1, 0, "big", 0, 999, 1000), 500),
            part(2, 30, "big", 600, 999, 1000),
        ];
        let t = judge(&cut_scenario(), &clean, 0, &run, 0);
        assert_eq!(t.standing, Standing::Broke);
        assert!(
            t.reasons()[0].contains("bytes are missing"),
            "{:?}",
            t.reasons()
        );
        // a range's own cut is made good by that range's rest, not by the next range
        let clean = vec![
            part(1, 0, "big", 0, 499, 1000),
            part(2, 10, "big", 500, 999, 1000),
        ];
        let run = vec![
            cut(part(1, 0, "big", 0, 499, 1000), 250),
            part(2, 10, "big", 500, 999, 1000),
        ];
        let t = judge(&cut_scenario(), &clean, 0, &run, 0);
        assert_eq!(
            (t.standing, t.retried),
            (Standing::Broke, 0),
            "{}",
            t.line()
        );
        // a key read twice on purpose: the second read is not the first one's
        let clean = vec![
            part(1, 0, "big", 0, 999, 1000),
            part(2, 100, "big", 0, 999, 1000),
        ];
        let run = vec![
            cut(part(1, 0, "big", 0, 999, 1000), 500),
            part(2, 100, "big", 0, 999, 1000),
        ];
        let t = judge(&cut_scenario(), &clean, 0, &run, 0);
        assert_eq!(
            (t.standing, t.retried),
            (Standing::Broke, 0),
            "{}",
            t.line()
        );
    }

    #[test]
    fn a_commit_made_twice_over_a_lost_race_is_broke() {
        let log = |n: u64| format!("t/_delta_log/{n:020}.json");
        let clean = vec![
            put(1, 0, "t/part-1.parquet", 200),
            create(2, 10, &log(1), 200),
        ];
        // as a 32.0 trial ran it: the write told 412 was in the store, and
        // the writer read the log, found its own commit there, took it for
        // the one that won and committed its rows again as the next number
        let run = vec![
            put(1, 0, "t/part-1.parquet", 200),
            race(create(2, 10, &log(1), 412), Some(200)),
            get(3, 20, &log(1), 200),
            create(4, 45, &log(2), 200),
        ];
        let t = judge(&lost_race_scenario(), &clean, 0, &run, 0);
        assert_eq!(t.standing, Standing::Broke, "{}", t.line());
        assert_eq!(
            t.reasons(),
            [
                "1 commit more in the table's log than the clean run makes: what a lost commit wrote was committed twice"
            ]
        );
        assert_eq!(t.at().as_ref().unwrap().key, format!("b/{}", log(1)));
        // so for a run that makes its two commits and one more
        let clean2 = vec![create(1, 0, &log(1), 200), create(2, 100, &log(2), 200)];
        let run2 = vec![
            race(create(1, 0, &log(1), 412), None),
            create(2, 30, &log(1), 200),
            create(3, 100, &log(2), 200),
            create(4, 130, &log(3), 200),
        ];
        let t = judge(&lost_race_scenario(), &clean2, 0, &run2, 0);
        assert_eq!(t.standing, Standing::Broke, "{}", t.line());
        // and not for one that makes them once each
        let t = judge(&lost_race_scenario(), &clean2, 0, &run2[..3], 0);
        assert_eq!(t.standing, Standing::Survived, "{}", t.line());
        // a writer that steps to the next number unread, each held in its
        // turn: nothing was run again, whatever followed what
        let stepped = vec![
            race(create(1, 0, &log(1), 412), None),
            race(create(2, 30, &log(2), 412), None),
            race(create(3, 60, &log(3), 412), None),
        ];
        let t = judge(&lost_race_scenario(), &clean2, 0, &stepped, 1);
        assert_eq!(
            (t.standing, t.races, t.retried),
            (Standing::Broke, 3, 0),
            "{}",
            t.line()
        );
    }

    #[test]
    fn a_lost_race_is_run_again_by_the_next_commit_in_the_log() {
        let log = |n: u64| format!("t/_delta_log/{n:020}.json");
        let clean = vec![
            put(1, 0, "t/part-1.parquet", 200),
            create(2, 10, &log(1), 200),
        ];
        // told 412 (its write in no store), it reads the log, finds no
        // commit there and writes the same number again
        let run = vec![
            put(1, 0, "t/part-1.parquet", 200),
            race(create(2, 10, &log(1), 412), None),
            get(3, 20, &log(1), 404),
            create(4, 45, &log(1), 200),
        ];
        let t = judge(&lost_race_scenario(), &clean, 0, &run, 0);
        assert_eq!(t.standing, Standing::Survived, "{}", t.line());
        assert_eq!((t.faults, t.races, t.retried, t.attempts), (1, 1, 1, 2));
        assert_eq!(t.backoff_ms, Some([30.0, 30.0, 30.0]));
        // it wrote its data again under another name and left the first
        let mut again = run.clone();
        again.insert(3, put(9, 30, "t/part-2.parquet", 200));
        let t = judge(&lost_race_scenario(), &clean, 0, &again, 0);
        assert_eq!(t.standing, Standing::Degraded);
        assert!(
            t.reasons()[0].starts_with("1 more object left than the clean run leaves"),
            "{:?}",
            t.reasons()
        );
        // it wrote its data again under the same name: one object, as the
        // clean run leaves, however many times it was uploaded
        let mut same = run.clone();
        same.insert(3, put(9, 30, "t/part-1.parquet", 200));
        let t = judge(&lost_race_scenario(), &clean, 0, &same, 0);
        assert_eq!(t.standing, Standing::Survived, "{}", t.line());
        // it never commits again and exits 0: the commit is lost in silence
        let t = judge(&lost_race_scenario(), &clean, 0, &run[..2], 0);
        assert_eq!(t.standing, Standing::Broke);
        assert_eq!(
            t.reasons(),
            [
                "1 conditional write lost its race: no commit followed it and nothing read back what won, and the program exited 0"
            ]
        );
        assert_eq!(t.at().as_ref().unwrap().key, format!("b/{}", log(1)));
        assert_eq!(t.advice().as_ref().unwrap().key, "trial.advice.race");
        // (a 32.0 trial's run, whose lost write the store held) it reads
        // the key it lost, finds its write there and carries on: the store
        // holds what the clean run's does, and nothing more
        let run = [
            put(1, 0, "t/part-1.parquet", 200),
            race(create(2, 10, &log(1), 412), Some(200)),
            get(3, 20, &log(1), 200),
        ];
        let t = judge(&lost_race_scenario(), &clean, 0, &run, 0);
        assert_eq!(t.standing, Standing::Survived, "{}", t.line());
        assert_eq!((t.read_back, t.retried, t.dropped_writes), (1, 0, 0));
        assert_eq!((t.at().clone(), t.advice().clone()), (None, None));
        assert_eq!(
            t.line(),
            "1 fault, 0 retried · 1 lost write read back and not written again: the store has it (sonde let it through), so no commit is missing · 1.5× the requests"
        );
        // as Lance does: its other commits follow, each made
        let more = vec![
            create(1, 0, &log(1), 200),
            create(2, 50, &log(2), 200),
            create(3, 90, &log(3), 200),
        ];
        let lance = vec![
            race(create(1, 0, &log(1), 412), Some(200)),
            get(2, 10, &log(1), 200),
            create(3, 50, &log(2), 200),
            create(4, 90, &log(3), 200),
        ];
        let t = judge(&lost_race_scenario(), &more, 0, &lance, 0);
        assert_eq!(
            (t.standing, t.read_back),
            (Standing::Survived, 1),
            "{}",
            t.line()
        );
        // read back, and a commit it meant to make after it never made
        let t = judge(&lost_race_scenario(), &more, 0, &lance[..3], 0);
        assert_eq!(t.standing, Standing::Broke, "{}", t.line());
        // an If-Match answered without the store has nothing to read back
        // (the next test), and a 412 never looked into is given up
        // two commits meant, the first lost and never run again
        let clean2 = vec![create(1, 0, &log(1), 200), create(2, 100, &log(2), 200)];
        let run2 = vec![
            race(create(1, 0, &log(1), 412), Some(200)),
            create(2, 100, &log(2), 200),
        ];
        let t = judge(&lost_race_scenario(), &clean2, 0, &run2, 0);
        assert_eq!(
            (t.retried, t.standing),
            (0, Standing::Broke),
            "{}",
            t.line()
        );
        // it writes the contested key without its condition
        let run = vec![
            race(create(2, 10, &log(1), 412), Some(200)),
            put(3, 40, &log(1), 200),
        ];
        let t = judge(&lost_race_scenario(), &clean, 0, &run, 0);
        assert_eq!(t.standing, Standing::Broke);
        assert!(
            t.reasons()
                .iter()
                .any(|r| r.contains("without a condition")),
            "{:?}",
            t.reasons()
        );
    }

    /// 32.0 read a failed write as sent again whenever the run had as many
    /// answers for it as the clean run: a write that succeeded before the
    /// failure and an error after it were two.
    #[test]
    fn a_failed_write_is_not_made_good_by_an_error_after_it() {
        let refusal = |id, at| {
            let mut r = put(id, at, "state", 403);
            r.lists_mut()
                .response_headers
                .push(Header::new("x-sonde-policy", "no-delete"));
            r
        };
        // the program writes its state twice
        let clean = vec![put(1, 0, "state", 200), put(2, 100, "state", 200)];
        for last in [refusal(3, 130), put(3, 130, "state", 403)] {
            let policy = sonde_proxy::refused_by_policy(&last);
            let run = vec![
                put(1, 0, "state", 200),
                fault(put(2, 100, "state", 503), "slowdown"),
                last,
            ];
            let t = judge(&slowdown(), &clean, 0, &run, 0);
            // its second write was never made, and it said all was well
            assert_ne!(t.standing, Standing::Survived, "{}", t.line());
            assert_eq!((t.retried, t.dropped_writes), (0, 1), "{}", t.line());
            let want = if policy {
                Standing::Refused
            } else {
                Standing::Broke
            };
            assert_eq!(t.standing, want, "{:?}", t.reasons());
        }
        // sent again and made: survived, as before
        let run = vec![
            put(1, 0, "state", 200),
            fault(put(2, 100, "state", 503), "slowdown"),
            put(3, 130, "state", 200),
        ];
        let t = judge(&slowdown(), &clean, 0, &run, 0);
        assert_eq!((t.standing, t.retried), (Standing::Survived, 1));
        // a key the clean run never wrote: an error after its failure is
        // no write either
        let run = vec![
            fault(put(1, 0, "other", 503), "slowdown"),
            put(2, 30, "other", 403),
        ];
        let t = judge(&slowdown(), &clean, 0, &run, 0);
        assert_eq!(t.dropped_writes, 1, "{}", t.line());
    }

    #[test]
    fn a_fenced_slatedb_writer_that_stops_is_not_broke() {
        let wal = |n: u64| format!("db/wal/{n:020}.sst");
        let clean = vec![create(1, 0, &wal(1), 200), create(2, 50, &wal(2), 200)];
        let run = vec![race(create(1, 0, &wal(1), 412), Some(200))];
        let t = judge(&lost_race_scenario(), &clean, 0, &run, 1);
        assert_eq!(t.standing, Standing::Survived, "{}", t.line());
        assert!(t.fenced);
        assert_eq!(
            t.line(),
            "1 fault, 0 retried · fenced: it stopped at the 412 (exit 1) and wrote nothing after, as SlateDB means a writer to · 0.5× the requests"
        );
        // fenced, and it wrote on all the same
        let run = vec![
            race(create(1, 0, &wal(1), 412), Some(200)),
            put(2, 30, "db/compacted/x.sst", 200),
        ];
        let t = judge(&lost_race_scenario(), &clean, 0, &run, 1);
        assert_eq!((t.standing, t.fenced), (Standing::Broke, false));
        // any other log is not fenced by a 412: stopping is giving up
        let clean = vec![create(1, 0, "t/_delta_log/00000000000000000001.json", 200)];
        let run = vec![race(
            create(1, 0, "t/_delta_log/00000000000000000001.json", 412),
            Some(200),
        )];
        let t = judge(&lost_race_scenario(), &clean, 0, &run, 1);
        assert_eq!((t.standing, t.fenced), (Standing::Broke, false));
    }

    /// 27.0's review: a later reason set degraded over an earlier broke.
    #[test]
    fn a_later_reason_never_lowers_a_broke_standing() {
        let wal = |n: u64| format!("db/wal/{n:020}.sst");
        let log = "t/_delta_log/00000000000000000001.json";
        let clean = vec![
            create(1, 0, log, 200),
            create(2, 10, &wal(1), 200),
            part(3, 20, "big", 0, 999, 1000),
        ];
        // fenced (its exit not held against it), a hole in what it read
        // (broke), and a log write given up after its 412 (degraded)
        let run = vec![
            race(create(1, 0, log, 412), Some(200)),
            race(create(2, 10, &wal(1), 412), Some(200)),
            cut(part(3, 20, "big", 0, 999, 1000), 500),
            part(4, 30, "big", 600, 999, 1000),
        ];
        let t = judge(&lost_race_scenario(), &clean, 0, &run, 1);
        assert!(t.fenced, "{}", t.line());
        assert!(
            t.reasons().iter().any(|r| r.contains("bytes are missing")),
            "{:?}",
            t.reasons()
        );
        assert_eq!(t.standing, Standing::Broke, "{}", t.line());
    }

    #[test]
    fn an_if_match_sent_again_unchanged_would_lose_again() {
        let swap = |id, at, etag: &str, status| {
            let mut r = put(id, at, "pointer", status);
            r.lists_mut()
                .request_headers
                .push(Header::new("If-Match", etag));
            r
        };
        let clean = vec![get(1, 0, "pointer", 200), swap(2, 10, "\"v1\"", 200)];
        let run = vec![
            get(1, 0, "pointer", 200),
            race(swap(2, 10, "\"v1\"", 412), None),
            swap(3, 40, "\"v1\"", 200),
        ];
        let t = judge(&lost_race_scenario(), &clean, 0, &run, 0);
        assert_eq!(
            (t.retried, t.standing),
            (1, Standing::Degraded),
            "{}",
            t.line()
        );
        // read again first: another ETag, or the same one read anew
        let run = vec![
            get(1, 0, "pointer", 200),
            race(swap(2, 10, "\"v1\"", 412), None),
            get(3, 20, "pointer", 200),
            swap(4, 40, "\"v2\"", 200),
        ];
        let t = judge(&lost_race_scenario(), &clean, 0, &run, 0);
        assert_eq!(
            (t.retried, t.standing),
            (1, Standing::Survived),
            "{}",
            t.line()
        );
        // the same ETag, read anew: the write was answered in the store's
        // place, so the object is as it was and the ETag is the right one
        let run = vec![
            get(1, 0, "pointer", 200),
            race(swap(2, 10, "\"v1\"", 412), None),
            get(3, 20, "pointer", 200),
            swap(4, 40, "\"v1\"", 200),
        ];
        let t = judge(&lost_race_scenario(), &clean, 0, &run, 0);
        assert_eq!(
            (t.retried, t.standing),
            (1, Standing::Survived),
            "{}",
            t.line()
        );
    }

    /// eval41 A5: a LIST given up at one line and five GETs at another named
    /// only the LIST's line: each line that sent a read given up is named,
    /// with how many, the first's first.
    #[test]
    fn every_line_that_sent_a_read_given_up_is_named() {
        let from = |mut r: Record, at: &str| {
            r.lists_mut()
                .request_headers
                .push(Header::new(sonde_proxy::callers::CALLER_HEADER, at));
            r
        };
        let clean = vec![
            get(1, 0, "a", 200),
            get(2, 10, "b", 200),
            get(3, 20, "c", 200),
        ];
        let run = vec![
            from(fault(get(1, 0, "a", 503), "slowdown"), "job.py:5 <module>"),
            from(fault(get(2, 10, "b", 503), "slowdown"), "job.py:8 <module>"),
            from(fault(get(3, 20, "c", 503), "slowdown"), "job.py:8 <module>"),
        ];
        let t = judge(&slowdown(), &clean, 0, &run, 0);
        assert!(
            t.reasons()[0].starts_with("gave up on 3 failed reads"),
            "{:?}",
            t.reasons()
        );
        let f = t.finding.as_ref().unwrap();
        assert_eq!(
            f.callers,
            [
                ("job.py:5 <module>".to_string(), 1),
                ("job.py:8 <module>".to_string(), 2)
            ]
        );
        let o = &findings(std::slice::from_ref(&t))[0];
        let at: Vec<(&str, usize)> = o
            .callers
            .iter()
            .map(|c| (c.place.as_str(), c.requests))
            .collect();
        assert_eq!(at, [("job.py:5 <module>", 1), ("job.py:8 <module>", 2)]);
    }

    #[test]
    fn a_broke_verdict_says_where_and_what_to_change() {
        let from = |mut r: Record| {
            r.lists_mut().request_headers.push(Header::new(
                sonde_proxy::callers::CALLER_HEADER,
                "/home/me/job/etl.py:12 in save",
            ));
            r.lists_mut().request_headers.push(Header::new(
                "User-Agent",
                "Boto3/1.34.0 md/Botocore#1.34.0 ua/2.0",
            ));
            r
        };
        let clean = vec![put(1, 0, "state", 200), get(2, 10, "job", 200)];
        let run = vec![
            from(fault(get(2, 0, "job", 503), "slowdown")),
            from(fault(put(1, 10, "state", 503), "slowdown")),
        ];
        let t = judge(&slowdown(), &clean, 0, &run, 0);
        assert_eq!(t.standing, Standing::Broke);
        // the first reason's request: the read given up on is said first
        // (24.0 said the write's place after the read's reason)
        assert!(t.reasons()[0].starts_with("gave up on 1 failed read"));
        assert_eq!(
            t.at(),
            Some(Where {
                kind: "GetObject".into(),
                key: "b/job".into(),
                caller: Some("/home/me/job/etl.py:12 in save".into()),
            })
        );
        let a = t.advice().unwrap();
        assert_eq!(a.key, "trial.advice.retries");
        assert_eq!(a.args["sdk"], "boto3 1.34");
        assert!(a.args["setting"].contains("retries="), "{a:?}");
        // the verdict's line is its figures: why, where and what to change
        // are its finding's
        let line = t.line();
        assert!(
            !line.contains("gave up") && !line.contains(" at "),
            "{line}"
        );
        // a finding of the clean run: at the program's line, with no saving,
        // and the fix for its SDK
        let found = findings(std::slice::from_ref(&t));
        assert_eq!(found.len(), 1);
        let o = &found[0];
        assert_eq!((o.level, o.identity.as_str()), ("warn", "trial|slowdown"));
        assert!(
            o.text
                .starts_with("broke under slowdown: gave up on 1 failed read"),
            "{}",
            o.text
        );
        assert_eq!(o.phrases[0].key, "trial.brokeUnder");
        assert_eq!(o.phrases[1].key, "trial.why.reads");
        assert_eq!(o.phrases[1].args["n"].as_ref() as &str, "1");
        assert_eq!(o.callers[0].place, "/home/me/job/etl.py:12 in save");
        assert_eq!(o.callers[0].line, Some(12));
        assert!(o.saving.is_none() && o.saves_requests == 0 && o.saves_ms == 0.0);
        let fix = crate::fixes::for_sdk(&o.fixes, o.sdk.as_deref()).unwrap();
        assert_eq!(fix.sdk, "python");
        assert!(
            fix.code.starts_with("# boto3 1.34 did not send it again")
                && fix.code.contains("retries={\"mode\": \"standard\"}")
                && !fix.code.contains("max_attempts"),
            "{}",
            fix.code
        );
        for lang in ["js", "go", "java"] {
            assert!(o.fixes.iter().any(|f| f.sdk == lang), "{lang}");
        }
        // kept with the verdict, read back the same; written without it
        let j = serde_json::to_value(&t).unwrap();
        assert_eq!(j["finding"]["where"]["kind"], "GetObject");
        let back: Trial = serde_json::from_value(j).unwrap();
        assert_eq!(back, t);
        let shown = serde_json::to_value(t.verdict()).unwrap();
        for gone in ["finding", "reasons", "reasonsText", "where", "advice"] {
            assert!(shown.get(gone).is_none(), "{gone}: {shown:#}");
        }
        // a program that survived has neither
        let run = vec![
            fault(put(1, 0, "state", 503), "slowdown"),
            put(2, 30, "state", 200),
            get(3, 40, "job", 200),
        ];
        let t = judge(&slowdown(), &clean, 0, &run, 0);
        assert_eq!((t.at(), t.advice()), (None, None));
        // an SDK sonde has no setting for: the rule itself
        let run = vec![fault(put(1, 0, "state", 503), "slowdown")];
        let t = judge(&slowdown(), &clean, 0, &run, 0);
        assert_eq!(t.advice().unwrap().key, "trial.advice.retry");
    }

    #[test]
    fn a_skewed_clock_is_offered_only_to_an_sdk_that_retries_it() {
        let sent_by = |agent: &str| {
            let mut r = get(1, 0, "a", 200);
            r.lists_mut()
                .request_headers
                .push(Header::new("User-Agent", agent));
            r
        };
        let skew = |c: &[Record]| choose(c, "").iter().any(|s| s.name == "skew");
        assert!(skew(&[sent_by("aws-sdk-java/2.25.1 ua/2.0 os/linux")]));
        assert!(skew(&[sent_by("aws-sdk-js/3.600.0 ua/2.1 os/linux")]));
        // botocore does not retry it: a "broke" no code can change
        let boto = sent_by("Boto3/1.34.0 md/Botocore#1.34.0 ua/2.0 Botocore/1.34.0");
        assert!(!skew(std::slice::from_ref(&boto)));
        assert!(!skew(&[get(1, 0, "a", 200)]), "an SDK not known");
        assert!(
            !skew(&[sent_by("aws-sdk-java/2.25.1"), boto]),
            "one request by boto3 among them"
        );
    }

    #[test]
    fn a_refusal_by_the_policy_is_its_own_outcome_never_broke() {
        let clean = vec![put(1, 0, "etl-clean/state", 200)];
        let mut refused = put(1, 0, "etl-slowdown/state", 403);
        refused.rare_mut().error_body = Some("sonde refused PutObject".into());
        refused
            .lists_mut()
            .response_headers
            .push(Header::new("x-sonde-proxy", "refused"));
        refused
            .lists_mut()
            .response_headers
            .push(Header::new("x-sonde-policy", "no-delete"));
        let run = vec![refused];
        let t = judge(&slowdown(), &clean, 0, &run, 1);
        assert_eq!(t.standing, Standing::Refused);
        assert_eq!(t.standing.label(), "refused");
        assert_eq!(
            t.reasons()[0],
            "refused by the recording policy (no-delete): 1 request more than in the clean run, so what the program does under the fault cannot be told"
        );
        // its key has the run's place already: not told to add one
        assert_eq!(
            t.advice().as_ref().unwrap().key,
            "trial.advice.policy.placed"
        );
        assert_eq!(t.at().as_ref().unwrap().key, "b/etl-slowdown/state");
        assert_eq!(worst(std::slice::from_ref(&t)), Some(Standing::Refused));
        // a key the same in every run is told to take one
        let mut shared = run[0].clone();
        shared.key = Some("state".into());
        let t = judge(&slowdown(), &[put(1, 0, "state", 200)], 0, &[shared], 1);
        assert_eq!(t.advice().as_ref().unwrap().key, "trial.advice.policy");
        // refused in the clean run as well: the program's own, judged as ever
        let t = judge(&slowdown(), &run, 0, &run, 1);
        assert_eq!(t.standing, Standing::Broke);
    }

    #[test]
    fn a_commands_trial_places_are_read_from_its_words() {
        let w = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            places(&w(&["python3", "etl.py", "t{trial}/"]), "clean"),
            ["tclean"]
        );
        assert_eq!(
            places(&w(&["--out=s3://b/etl-{trial}/x"]), "slowdown"),
            ["b/etl-slowdown"]
        );
        assert_eq!(
            places(&w(&["{trial}/{trial}.json"]), "error"),
            ["error/error"]
        );
        assert!(places(&w(&["etl.py", "out/"]), "clean").is_empty());
    }

    #[test]
    fn verdicts_are_kept_per_program_and_say_what_changed() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        let at = |day: i64| DateTime::from_timestamp(1_700_000_000 + day * 86_400, 0).unwrap();
        let clean = vec![put(1, 0, "state", 200)];
        let run = vec![fault(put(1, 0, "state", 503), "slowdown")];
        let broke = judge(&slowdown(), &clean, 0, &run, 0);
        assert_eq!(broke.standing, Standing::Broke);
        let mut fixed = broke.clone();
        fixed.standing = Standing::Survived;
        record(dir, "p", "r1.sonde", at(0), std::slice::from_ref(&broke)).unwrap();
        record(dir, "p", "r2.sonde", at(1), std::slice::from_ref(&fixed)).unwrap();
        let shown = |run: &str, t: &Trial| {
            let mut v = vec![t.clone()];
            with_history(dir, "p", run, &mut v);
            v.remove(0)
        };
        let now = shown("r2.sonde", &fixed);
        assert_eq!(now.history.len(), 2);
        let said = format!("broke on {}, survived since", day(at(0)));
        assert_eq!(now.since().as_deref(), Some(said.as_str()));
        assert!(now.line().starts_with(&said), "{}", now.line());
        // an older run: its history up to its own verdict, nothing to say
        let then = shown("r1.sonde", &broke);
        assert_eq!(then.history.len(), 1);
        assert_eq!(then.since(), None);
        // survived again: still since the change
        record(dir, "p", "r3.sonde", at(2), std::slice::from_ref(&fixed)).unwrap();
        assert_eq!(
            shown("r3.sonde", &fixed).since().as_deref(),
            Some(said.as_str())
        );
        // a run the verdicts do not name has none
        assert!(shown("other.sonde", &fixed).history.is_empty());
        // only ever survived: since when
        record(dir, "q", "q1.sonde", at(0), std::slice::from_ref(&fixed)).unwrap();
        record(dir, "q", "q2.sonde", at(3), std::slice::from_ref(&fixed)).unwrap();
        let mut v = vec![fixed.clone()];
        with_history(dir, "q", "q2.sonde", &mut v);
        assert_eq!(v[0].since(), Some(format!("survived since {}", day(at(0)))));
        // kept: at most HISTORY_KEPT a scenario
        for _ in 0..HISTORY_KEPT + 3 {
            record(dir, "q", "q.sonde", at(4), std::slice::from_ref(&fixed)).unwrap();
        }
        assert_eq!(read_verdicts(dir)["q"]["slowdown"].len(), HISTORY_KEPT);
    }

    /// 28.0 kept a trial's advice apart from the findings, with `--again`
    /// to try what broke: a verdict not survived is a finding, and trying
    /// again reads it new, open, or fixed once the scenario is survived.
    #[test]
    fn a_trials_findings_are_new_open_and_fixed_over_its_verdicts() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        let at = |day: i64| DateTime::from_timestamp(1_700_000_000 + day * 86_400, 0).unwrap();
        let clean = vec![put(1, 0, "state", 200)];
        let run = vec![fault(put(1, 0, "state", 503), "slowdown")];
        let broke = judge(&slowdown(), &clean, 0, &run, 0);
        let mut fixed = broke.clone();
        (fixed.standing, fixed.finding) = (Standing::Survived, None);
        let tried = |run: &str, day: i64, t: &Trial| {
            record(dir, "p", run, at(day), std::slice::from_ref(t)).unwrap();
            let mut v = vec![t.clone()];
            with_history(dir, "p", run, &mut v);
            changes(&v)
        };
        let first = tried("r1.sonde", 0, &broke);
        assert_eq!(first.len(), 1);
        assert_eq!(
            (first[0].state, first[0].identity.as_str()),
            (crate::fixloop::State::New, "trial|slowdown")
        );
        assert!(first[0].text.starts_with("broke under slowdown: "));
        let again = tried("r2.sonde", 1, &broke);
        assert_eq!(again[0].state, crate::fixloop::State::Open);
        let then = tried("r3.sonde", 2, &fixed);
        assert_eq!(then[0].state, crate::fixloop::State::Fixed);
        assert_eq!(then[0].text, "survives slowdown now");
        // survived again: nothing moved, nothing said
        assert!(tried("r4.sonde", 3, &fixed).is_empty());
        // a survived verdict is no finding
        assert!(findings(&[fixed]).is_empty());
    }

    #[test]
    fn verdicts_written_at_once_are_all_kept() {
        let dir = tempfile::tempdir().unwrap();
        let clean = vec![put(1, 0, "state", 200)];
        let run = vec![fault(put(1, 0, "state", 503), "slowdown")];
        let broke = judge(&slowdown(), &clean, 0, &run, 0);
        let at = DateTime::from_timestamp(1_700_000_000, 0).unwrap();
        std::thread::scope(|s| {
            for i in 0..16 {
                let (dir, broke) = (dir.path(), &broke);
                s.spawn(move || {
                    record(
                        dir,
                        &format!("p{i}"),
                        "r.sonde",
                        at,
                        std::slice::from_ref(broke),
                    )
                    .unwrap()
                });
            }
        });
        assert_eq!(read_verdicts(dir.path()).len(), 16);
    }
}
