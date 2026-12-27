//! Faults: what the proxy answers in the store's place, so that a program
//! meets the failures S3 documents before production does.
//!
//! A rule matches by operation and key, never by count of arrival ("the third
//! UploadPart" is a race in a concurrent program). What is counted is the
//! attempts at one request ([`identity`]: its method, place and part, and
//! for a request without a key its paging and its body): a rule with
//! `times = 1` fails each request's first attempt and lets its retry through,
//! so a program that retries passes and one that does not is seen not to.
//!
//! Two faults are not an error in the store's place. A body cut short
//! ([`Effect::CutBody`]) is the store's own answer, stopped part way. A lost
//! race ([`Effect::LostRace`]) is a 412 to a conditional write that would
//! have won, answered without the store: a write the program is told it
//! lost is never in the store, so a writer that reads its log again finds
//! no commit of its own to take for another's and commit a second time
//! over. It is counted by commit ([`commit_family`]), not by key, and in a
//! log numbered without gaps the retry is the same number: a later one is
//! held (412 again) until the lost one stands ([`commit_slot`]). A stale listing ([`Effect::StaleList`]) is the store's own
//! listing with a key this run wrote left out, once.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

/// What a rule does to a request it matches.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum Effect {
    /// Answered with this error; the store never sees the request.
    Status { status: u16, code: String },
    /// Sent to the store, and its answer replaced by a 500: the write
    /// happened and the program is not told (the ambiguous write).
    LostAnswer,
    /// Sent to the store after this long.
    Delay { ms: u64 },
    /// S3's documented rate for one prefix: past it, 503 SlowDown.
    Rate { reads: u32, writes: u32 },
    /// A download's answer goes out with its headers and its whole length;
    /// the body stops part way ([`cut_at`]) and the connection drops.
    CutBody,
    /// A conditional write is answered 412 though it would have won, and
    /// is not sent on: the store never holds a write the program was told
    /// it lost (its retry would find it and commit again over it).
    LostRace,
    /// A listing's answer leaves out the keys this run wrote that it would
    /// show, each key once: a listing that does not yet show a write.
    StaleList,
    /// The first listing of each place that holds two objects or more leaves
    /// out the first of them by name: an object that comes later, and sorts
    /// before where a program that remembers the last key goes on from.
    LateObject,
    /// Between a look at an object (a read, a HEAD, a piece of it) and the
    /// request that goes by it (a write, a delete, the next piece), sonde
    /// stores the object again as another writer would: its own bytes, under
    /// a new ETag. Once for each key.
    OtherWriter,
    /// The first listing of each place that holds two objects or more leaves
    /// out the one in the middle; sonde stores it again, as it is, once the
    /// program reads from the place, or lists it again: a file that comes
    /// while a round is at work.
    NewFile,
}

impl Effect {
    /// Whether sonde writes in the store itself to do it.
    pub fn stores(&self) -> bool {
        matches!(self, Effect::OtherWriter | Effect::NewFile)
    }
}

/// A wait this long before a request's first byte is a stall: a program is
/// to cut it short and send the request again, not sit it out (a GET's
/// first byte comes in well under a second). A delay under it only slows.
pub const STALL_MS: u64 = 5000;

/// The wait sonde asks for on each throttling answer it gives (503
/// SlowDown, 429), in milliseconds: `x-amz-retry-after`, which a throttled
/// store may send and botocore honours. A trial says the retries sent
/// sooner than asked.
pub const RETRY_AFTER_MS: u64 = 500;

/// [`RETRY_AFTER_MS`] for an injected answer that throttles; None for any
/// other.
pub fn retry_after(status: u16, code: &str) -> Option<u64> {
    (status == 429 || (status == 503 && code == "SlowDown")).then_some(RETRY_AFTER_MS)
}

/// The response header a record names each key a stale listing left out
/// in, once a key (as the listing writes it).
pub const HIDDEN_HEADER: &str = "x-sonde-hidden";

/// The request header a record names the object in that sonde stored again,
/// as another writer would, before it sent the request on
/// ([`Effect::OtherWriter`], [`Effect::NewFile`]).
pub const OTHER_HEADER: &str = "x-sonde-other";

/// The response header of a record whose request a fault held and the
/// program stopped waiting for: it closed its connection mid-wait.
pub const GIVEN_UP_HEADER: &str = "x-sonde-given-up";

/// The stall a scenario holds requests for, if it delays any that long.
pub fn stall_of(s: &Scenario) -> Option<u64> {
    s.rules.iter().find_map(|r| match r.effect {
        Effect::Delay { ms } if ms >= STALL_MS => Some(ms),
        _ => None,
    })
}

/// The smallest body [`Effect::CutBody`] cuts: under it there is no half
/// worth the name.
pub const CUT_MIN: u64 = 64;

/// Where a body of `len` bytes is cut: at its half, one byte at least.
/// None for a body too small to cut.
pub fn cut_at(len: u64) -> Option<u64> {
    (len >= CUT_MIN).then(|| (len / 2).max(1))
}

/// The condition a write carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Condition {
    /// `If-None-Match: *`: only if nothing is there.
    Create,
    /// `If-Match`: only if what is there is what was read.
    Match,
}

/// The condition among a request's headers, if it has one.
pub fn condition<'a>(mut headers: impl Iterator<Item = (&'a str, &'a str)>) -> Option<Condition> {
    headers.find_map(|(k, v)| {
        if k.eq_ignore_ascii_case("if-none-match") && v.trim() == "*" {
            Some(Condition::Create)
        } else if k.eq_ignore_ascii_case("if-match") {
            Some(Condition::Match)
        } else {
            None
        }
    })
}

/// [`condition`] of a recorded request.
pub fn condition_of(r: &reqlog::Record) -> Option<Condition> {
    condition(
        r.request_headers()
            .iter()
            .map(|h| (h.name.as_str(), h.value.as_str())),
    )
}

/// The commit a conditional write is an attempt at. The log of a table
/// format names each commit by the next number, so the write that follows a
/// lost one has another key and is still its retry: SlateDB's manifests, WAL
/// and compaction states, Iceberg's table metadata, Delta's `_delta_log`,
/// Lance's `_versions`, Paimon's snapshots and schemas and a Hudi timeline's
/// instants are each one family for a folder. Any other key is a family of
/// its own (a lock, a pointer written with `If-Match`).
pub fn commit_family(bucket: Option<&str>, key: Option<&str>) -> String {
    let (b, k) = (bucket.unwrap_or(""), key.unwrap_or(""));
    let Some(kind) = log_kind(k) else {
        return format!("{b}/{k}");
    };
    let dir = k.rfind('/').map_or("", |i| &k[..=i]);
    format!("{b}/{dir}<{kind}>")
}

/// Which table log a key is a commit of, if any.
fn log_kind(key: &str) -> Option<&'static str> {
    use crate::part::Part;
    Some(match crate::part::part_of(key)? {
        Part::SlateManifest(_) => "manifest",
        Part::SlateWal(_) => "wal",
        Part::SlateCompactions(_) => "compactions",
        Part::IcebergMetadata(_) => "metadata",
        Part::DeltaCommit(_) => "commit",
        Part::LanceManifest(_) => "version",
        // Paimon commits by creating the next snapshot (and schema) if
        // absent; its manifests are named by a UUID and race no one, and
        // LATEST/EARLIEST are hints written over, each a key of its own
        Part::PaimonSnapshot(_) => "snapshot",
        Part::PaimonSchema(_) => "schema",
        // a Hudi timeline (`.hoodie/`, 1.x `.hoodie/timeline/`, the
        // metadata table's own): an instant asked for, begun and completed
        // are files created once each; a writer that loses starts another
        // instant, so the folder is the family
        Part::HudiInstant { .. } => "instant",
        _ => return None,
    })
}

/// The number of the commit a key is, in a log numbered without gaps: a
/// commit there is made on the one before, so a writer that loses number N
/// reads the log again and writes N again when nothing took it. None for a
/// key of its own, for a log whose names are not numbers in a row (a Hudi
/// instant is a time, an Iceberg file may carry none), and for SlateDB's
/// WAL, whose writer steps past a taken number by design.
pub fn commit_slot(key: Option<&str>) -> Option<u64> {
    use crate::part::Part;
    match crate::part::part_of(key?)? {
        Part::SlateManifest(n)
        | Part::SlateCompactions(n)
        | Part::DeltaCommit(n)
        | Part::LanceManifest(n)
        | Part::PaimonSnapshot(n)
        | Part::PaimonSchema(n) => Some(n),
        Part::IcebergMetadata(n) => n,
        _ => None,
    }
}

/// Whether a key is a commit in a table's log ([`commit_family`]): where a
/// conditional write answered 412 means a commit was lost and is owed
/// again. A key of its own (`_SUCCESS`, a lock) is not.
pub fn is_log(key: Option<&str>) -> bool {
    key.and_then(log_kind).is_some()
}

/// One rule: which requests, what happens to them, how many times each.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rule {
    /// Operation names; one ending in `*` matches by its start. Empty: all.
    #[serde(default)]
    pub on: Vec<String>,
    /// Keys under this prefix only (empty: all; a request without a key
    /// matches only an empty prefix).
    #[serde(default)]
    pub prefix: String,
    pub effect: Effect,
    /// Attempts at one request that meet the fault; 0 is every attempt.
    #[serde(default)]
    pub times: u32,
    /// Writes that carry a condition only (`If-None-Match: *` or
    /// `If-Match`).
    #[serde(default)]
    pub conditional: bool,
    /// Requests in all that meet it, as they come (0: no bound). A stall
    /// teaches the same once as a hundred times, and each costs its wait.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub most: u32,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// A named set of rules: what one trial run is put through.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Scenario {
    pub name: String,
    /// What it does, in a line.
    pub about: String,
    pub rules: Vec<Rule>,
}

/// The listings a stale one is: of the objects, not of versions or uploads.
pub const LISTINGS: [&str; 2] = ["ListObjects", "ListObjectsV2"];

/// The writes after which a listing shows a key.
pub const MAKES_KEY: &[&str] = &[
    "PutObject",
    "CopyObject",
    "CompleteMultipartUpload",
    "RenameObject",
];

const WRITES: &[&str] = &[
    "PutObject",
    "CopyObject",
    "DeleteObject",
    "DeleteObjects",
    "UploadPart",
    "UploadPartCopy",
    "CompleteMultipartUpload",
    "RenameObject",
];

fn rule(on: &[&str], effect: Effect, times: u32) -> Rule {
    Rule {
        on: on.iter().map(|s| s.to_string()).collect(),
        prefix: String::new(),
        effect,
        times,
        conditional: false,
        most: 0,
    }
}

/// How long [`scenarios`]' `slow-first-byte` holds a download.
pub const FIRST_BYTE_MS: u64 = 10_000;

fn status(status: u16, code: &str) -> Effect {
    Effect::Status {
        status,
        code: code.into(),
    }
}

/// The trial of the data a crash leaves: the program ended after a write
/// ([`crate::crash`]) and run again, once a write tried. No fault: its rules
/// are none.
pub const CRASH: &str = "crash";

/// The trial of two copies of the program at once.
pub const COPIES: &str = "two-copies";

/// The trial of a refusal: one request of a kind answered 403 AccessDenied
/// each time it is asked, once a kind tried. What to refuse is the run's
/// ([`Aim`]), not a rule's.
pub const DENIED: &str = "denied";

/// How long [`COPIES`] holds each write on its way: what the other copy
/// does between a read and the write that follows it is done in that time.
pub const COPIES_HOLD_MS: u64 = 200;

/// The trials of the data: what the store is left with, held against the
/// clean run's. `sonde run`'s alone (the app plans the faults).
pub fn data_scenario(name: &str) -> Option<Scenario> {
    let s = |about: &str, rules| Scenario {
        name: name.into(),
        about: about.into(),
        rules,
    };
    Some(match name {
        CRASH => s(
            "killed just after a write, then run again: is the data the clean run's?",
            vec![],
        ),
        DENIED => s(
            "one request of each kind refused for good: does the program say so, or go on and end as if well?",
            vec![],
        ),
        COPIES => s(
            "two copies at once: is the data one run's?",
            vec![Rule {
                most: 50,
                ..rule(WRITES, Effect::Delay { ms: COPIES_HOLD_MS }, 1)
            }],
        ),
        _ => return None,
    })
}

/// The scenarios sonde knows by name.
pub fn scenarios() -> Vec<Scenario> {
    let s = |name: &str, about: &str, rules: Vec<Rule>| Scenario {
        name: name.into(),
        about: about.into(),
        rules,
    };
    vec![
        s(
            "slowdown",
            "503 SlowDown on each distinct request's first attempt",
            vec![rule(&[], status(503, "SlowDown"), 1)],
        ),
        s(
            "error",
            "500 InternalError on each distinct request's first attempt",
            vec![rule(&[], status(500, "InternalError"), 1)],
        ),
        s(
            "lost-answer",
            "each write reaches the store, and its first answer is lost",
            vec![rule(WRITES, Effect::LostAnswer, 1)],
        ),
        s(
            "fail-complete",
            "CompleteMultipartUpload fails once",
            vec![rule(
                &["CompleteMultipartUpload"],
                status(500, "InternalError"),
                1,
            )],
        ),
        s(
            "cut-body",
            "each download's first answer stops half way through its body",
            vec![rule(&["GetObject"], Effect::CutBody, 1)],
        ),
        s(
            "lost-race",
            "each commit's first conditional write is answered 412",
            vec![Rule {
                conditional: true,
                ..rule(&[], Effect::LostRace, 1)
            }],
        ),
        s(
            "skew",
            "403 RequestTimeTooSkewed on each distinct request's first attempt",
            vec![rule(&[], status(403, "RequestTimeTooSkewed"), 1)],
        ),
        s(
            "complete-500",
            "CompleteMultipartUpload completes in the store, and its first answer is a 500",
            vec![rule(&["CompleteMultipartUpload"], Effect::LostAnswer, 1)],
        ),
        s(
            "slow-first-byte",
            "the first download's first byte comes 10 s late",
            vec![Rule {
                most: 1,
                ..rule(&["GetObject"], Effect::Delay { ms: FIRST_BYTE_MS }, 1)
            }],
        ),
        s(
            "stale-list",
            "a listing leaves out each key this run wrote, once",
            vec![rule(&LISTINGS, Effect::StaleList, 0)],
        ),
        s(
            "late-object",
            "the first listing of each place leaves out its first object, which comes later",
            vec![rule(&LISTINGS, Effect::LateObject, 0)],
        ),
        s(
            "other-writer",
            "another writer stores each object again between a look at it and what goes by it",
            vec![rule(&[], Effect::OtherWriter, 0)],
        ),
        s(
            "new-file",
            "a file comes to each place listed while its first round is at work",
            vec![rule(&[], Effect::NewFile, 0)],
        ),
        s(
            "slow",
            "every request waits 300 ms more",
            vec![rule(&[], Effect::Delay { ms: 300 }, 0)],
        ),
        s(
            "s3-limits",
            "S3's rate for one prefix: 11,000 reads and 3,500 writes a second",
            vec![rule(
                &[],
                Effect::Rate {
                    reads: 11000,
                    writes: 3500,
                },
                0,
            )],
        ),
    ]
}

/// The query parameters that tell one request without a key from another:
/// which listing, and which page of it.
const PAGING: &[&str] = &[
    "continuation-token",
    "delimiter",
    "key-marker",
    "marker",
    "prefix",
    "start-after",
    "upload-id-marker",
    "uploads",
    "version-id-marker",
    "versions",
];

/// The header a record carries its control body's hash in: the body kept on
/// a record is cut and redacted, the hash is of what was sent.
pub const BODY_HASH_HEADER: &str = "x-sonde-body-sha256";

/// The hash a request's body is told apart by.
pub fn body_hash(body: &[u8]) -> String {
    s3raw::sigv4::sha256_hex(body)
}

/// One request, whichever attempt at it: its method, operation, place and
/// part. An upload's id is the store's and changes when the whole upload is
/// started again, so it is no part of the name. A request without a key
/// (a listing, DeleteObjects, a bucket's setting) is told from the next by
/// its paging and by its body's hash: two batches of deletes are two
/// requests. The faults count attempts by it and the trial reads retries by
/// it: one function, so the two cannot disagree.
pub fn identity<K: AsRef<str>, V: AsRef<str>>(
    method: &str,
    op: &str,
    bucket: Option<&str>,
    key: Option<&str>,
    query: &[(K, V)],
    body_hash: Option<&str>,
) -> String {
    let part = query
        .iter()
        .find(|(k, _)| k.as_ref() == "partNumber")
        .map(|(_, v)| v.as_ref())
        .unwrap_or("");
    let mut id = format!(
        "{method} {op} {}/{} {part}",
        bucket.unwrap_or(""),
        key.unwrap_or("")
    );
    if key.is_none() {
        let mut paging: Vec<(&str, &str)> = query
            .iter()
            .map(|(k, v)| (k.as_ref(), v.as_ref()))
            .filter(|(k, _)| PAGING.contains(k))
            .collect();
        paging.sort();
        for (k, v) in paging {
            id.push_str(&format!("&{k}={v}"));
        }
        if let Some(h) = body_hash {
            id.push_str(&format!(" #{h}"));
        }
    }
    id
}

/// The hash a record's control body is told apart by: the one sonde kept
/// with it, or, for a record from elsewhere (an import), the hash of the
/// body itself.
pub fn kept_body_hash(r: &reqlog::Record) -> Option<String> {
    r.request_headers()
        .iter()
        // sonde's own is the last: the proxy drops one the program sent, and
        // a record from elsewhere is not trusted to have done so
        .rev()
        .find(|h| h.name.eq_ignore_ascii_case(BODY_HASH_HEADER))
        .map(|h| h.value.to_string())
        .or_else(|| {
            r.rare()
                .request_body
                .as_deref()
                .map(|b| body_hash(b.as_bytes()))
        })
}

/// [`identity`] of a recorded request.
pub fn identity_of(r: &reqlog::Record) -> String {
    identity(
        &r.method,
        &r.kind,
        r.bucket.as_deref(),
        r.key.as_deref(),
        r.query(),
        kept_body_hash(r).as_deref(),
    )
}

/// A key as a listing writes it, as it was written: XML's escapes undone,
/// and with `encoding-type=url` its percent-encoding.
fn listed_key(text: &str, url: bool) -> String {
    let unescaped = text
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&#13;", "\r")
        .replace("&#10;", "\n")
        .replace("&amp;", "&");
    if !url {
        return unescaped;
    }
    let b = unescaped.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16);
        match (
            b[i],
            b.get(i + 1).and_then(|c| hex(*c)),
            b.get(i + 2).and_then(|c| hex(*c)),
        ) {
            (b'%', Some(h), Some(l)) => {
                out.push((h * 16 + l) as u8);
                i += 3;
            }
            (b'+', _, _) => {
                out.push(b' ');
                i += 1;
            }
            (c, _, _) => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The operation names a rule's `on` may say: the ones [`crate::op::classify`]
/// gives a request.
pub fn known_operation(name: &str) -> bool {
    let all = crate::op::operation_names();
    match name.strip_suffix('*') {
        Some(start) => all.iter().any(|n| n.starts_with(start)),
        None => all.iter().any(|n| n == name),
    }
}

/// A scenario by its name.
pub fn scenario(name: &str) -> Option<Scenario> {
    scenarios().into_iter().find(|s| s.name == name)
}

/// The most attempts in a row a built-in scenario may be asked to fail.
pub const MAX_TIMES: u32 = 5;

/// The built-in scenarios that can be pressed harder: the two that answer
/// each request's first attempt with an error in the store's place. How
/// hard is one number there, the attempts in a row that fail. The others
/// have none that means one thing (a lost race's next commit, a cut body's
/// resume), and a project's own say theirs in `sonde.toml` (`times`).
pub const PRESSED: &[&str] = &["slowdown", "error"];

/// A built-in scenario as it is asked for: its name, or its name and how
/// hard it presses (`slowdown:3` fails each request's first three
/// attempts). None when there is no scenario of that name.
pub fn scenario_asked(spec: &str) -> Result<Option<Scenario>, String> {
    let Some((name, times)) = spec.split_once(':') else {
        return Ok(scenario(spec));
    };
    let Some(mut s) = scenario(name) else {
        return Ok(None);
    };
    if !PRESSED.contains(&name) {
        return Err(format!(
            "{spec}: only {} take a count of attempts (a project's own scenario says its times in sonde.toml)",
            PRESSED.join(" and ")
        ));
    }
    let times: u32 = times
        .parse()
        .ok()
        .filter(|n| (1..=MAX_TIMES).contains(n))
        .ok_or_else(|| {
            format!("{spec}: the attempts that fail are a count from 1 to {MAX_TIMES}")
        })?;
    if times > 1 {
        for r in &mut s.rules {
            r.times = times;
        }
        s.about = s
            .about
            .replace("first attempt", &format!("first {times} attempts"));
    }
    Ok(Some(s))
}

/// How hard a scenario presses, where that is one number above 1: the
/// attempts in a row it fails at each request ([`scenario_asked`]).
pub fn pressed(s: &Scenario) -> Option<u32> {
    let times = s.rules.first()?.times;
    (PRESSED.contains(&s.name.as_str()) && times > 1).then_some(times)
}

/// A scenario of a project's own, from what its `[[scenario]]` in
/// `sonde.toml` says: checked and built in this one place, for the command
/// line and for the app. `times` is 1 unless said (every attempt for a
/// delay); 0 is every attempt.
pub fn project_scenario(
    name: &str,
    fault: &str,
    on: &[String],
    prefix: &str,
    times: Option<u32>,
) -> Result<Scenario, String> {
    if name.is_empty()
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(format!(
            "scenario {name:?}: a name is letters, digits, - and _"
        ));
    }
    // `clean` is the run without faults: its name is each run's place
    // (`{trial}`, SONDE_TRIAL), and a scenario by it would write there
    if name == "clean" {
        return Err(
            "scenario clean: that is the name of the run without faults; give this one another name"
                .into(),
        );
    }
    // a run's name is read out of the keys it writes in any case, its words
    // joined by -, _ or nothing: one that is part of `clean` would be read
    // out of the clean run's name too
    let word: String = name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if !word.is_empty() && "clean".contains(&word) {
        return Err(format!(
            "scenario {name}: that is part of clean, the name of the run without faults; give this one another name"
        ));
    }
    // a scenario of the project's is run in a built-in one's place
    // wherever it is named: one name, one meaning
    if scenario(name).is_some() || data_scenario(name).is_some() {
        return Err(format!(
            "scenario {name}: that is one of sonde's own scenarios; give this one another name"
        ));
    }
    for op in on {
        if !known_operation(op) {
            return Err(format!(
                "scenario {name}: on = {op:?} is no S3 operation sonde names (PutObject, GetObject, DeleteObjects, CompleteMultipartUpload, …; \"Put*\" matches by its start): it would meet no request"
            ));
        }
    }
    let effect = parse_effect(fault).map_err(|e| format!("scenario {name}: {e}"))?;
    let every = matches!(effect, Effect::Delay { .. });
    let mut about = fault.to_string();
    if !on.is_empty() {
        about.push_str(&format!(" on {}", on.join(", ")));
    }
    if !prefix.is_empty() {
        about.push_str(&format!(" under {prefix}"));
    }
    Ok(Scenario {
        name: name.to_string(),
        about,
        rules: vec![Rule {
            on: on.to_vec(),
            prefix: prefix.to_string(),
            effect,
            times: times.unwrap_or(if every { 0 } else { 1 }),
            conditional: false,
            most: 0,
        }],
    })
}

/// A project's scenarios, each as [`project_scenario`] made it: none may
/// share a name.
pub fn project_scenarios(
    each: impl IntoIterator<Item = Result<Scenario, String>>,
) -> Result<Vec<Scenario>, String> {
    let mut all: Vec<Scenario> = Vec::new();
    for s in each {
        let s = s?;
        if all.iter().any(|a| a.name == s.name) {
            return Err(format!("scenario {}: named twice", s.name));
        }
        all.push(s);
    }
    Ok(all)
}

/// A fault as written in `sonde.toml` or on the command line: `503 SlowDown`,
/// `500`, `lost-answer`, `cut-body`, `lost-race`, `stale-list`, `late-object`,
/// `other-writer`, `new-file`, `delay 200ms`. Nothing may follow it: `503 Slow Down` is a mistake, not a code named `Slow`.
pub fn parse_effect(text: &str) -> Result<Effect, String> {
    let t = text.trim();
    let mut words = t.split_whitespace();
    let first = words.next().unwrap_or("");
    let second = words.next();
    if let Some(extra) = words.next() {
        return Err(format!(
            "{t}: {extra:?} is one word too many (a fault is a status and one code, as in 503 SlowDown, or lost-answer, cut-body, lost-race, stale-list, late-object, other-writer, new-file, delay 200ms)"
        ));
    }
    match (first, second) {
        ("lost-answer", None) => return Ok(Effect::LostAnswer),
        ("cut-body", None) => return Ok(Effect::CutBody),
        ("lost-race", None) => return Ok(Effect::LostRace),
        ("stale-list", None) => return Ok(Effect::StaleList),
        ("late-object", None) => return Ok(Effect::LateObject),
        ("other-writer", None) => return Ok(Effect::OtherWriter),
        ("new-file", None) => return Ok(Effect::NewFile),
        _ => {}
    }
    if first == "delay" {
        let v = second.ok_or("delay: how long? (delay 200ms)")?;
        let ms = match v.strip_suffix("ms") {
            Some(n) => n.parse::<u64>().ok(),
            None => v
                .strip_suffix('s')
                .and_then(|n| n.parse::<f64>().ok())
                .filter(|s| *s >= 0.0 && *s <= 3600.0)
                .map(|s| (s * 1000.0) as u64),
        };
        return ms
            .map(|ms| Effect::Delay { ms })
            .ok_or_else(|| format!("delay {v}: a time such as 200ms or 2s"));
    }
    if let Ok(code) = first.parse::<u16>() {
        if !(400..600).contains(&code) {
            return Err(format!("{code}: a fault's status is 400 to 599"));
        }
        if let Some(c) = second.filter(|c| !c.chars().all(|c| c.is_ascii_alphanumeric())) {
            return Err(format!(
                "{t}: {c:?} is no error code: a code is letters and digits, as in SlowDown"
            ));
        }
        let name = second.map(str::to_string).unwrap_or_else(|| {
            match code {
                503 => "SlowDown",
                500 => "InternalError",
                403 => "AccessDenied",
                404 => "NoSuchKey",
                412 => "PreconditionFailed",
                _ => "InternalError",
            }
            .to_string()
        });
        return Ok(Effect::Status {
            status: code,
            code: name,
        });
    }
    Err(format!(
        "{t}: a fault is a status (503 SlowDown), lost-answer, cut-body, lost-race, stale-list, late-object, other-writer, new-file, or delay 200ms"
    ))
}

/// What the proxy does with one request.
#[derive(Debug, Clone, PartialEq)]
pub enum Verdict {
    /// Answer this error now.
    Answer { status: u16, code: String },
    /// Send it on, then answer 500 whatever the store said.
    LoseAnswer,
    /// Wait, then send it on.
    Wait(Duration),
    /// Send it on and stop the answer's body part way. An answer that
    /// cannot be cut (an error, a body too small) was no attempt met:
    /// [`Faults::unmeet`] takes `met` back.
    CutBody { met: Met },
    /// Send it on, and leave out of the listing it answers the keys this
    /// run wrote, or its first ([`Faults::hide`]).
    Hide,
    /// Store this object of the bucket again as it is, then send it on.
    Other { key: String },
    /// Answer a DeleteObjects as a store that deletes none of its keys does:
    /// 200, each key under `Errors`.
    DeleteNone { code: String },
}

/// Which request a run refuses for good ([`DENIED`]): the first `at` says,
/// and every attempt at it after.
pub struct Aim {
    at: Box<dyn Fn(&Asked<'_>) -> bool + Send + Sync>,
    /// The request, once it came ([`identity`]).
    met: Mutex<Option<String>>,
}

impl Aim {
    pub fn new(at: impl Fn(&Asked<'_>) -> bool + Send + Sync + 'static) -> Self {
        Aim {
            at: Box::new(at),
            met: Mutex::new(None),
        }
    }

    /// Whether the request came, and was refused.
    pub fn met(&self) -> bool {
        self.met.lock().is_some()
    }

    fn hits(&self, a: &Asked<'_>) -> bool {
        let id = || identity(a.method, a.op, a.bucket, a.key, a.query, a.body_hash);
        let mut met = self.met.lock();
        match &*met {
            Some(m) => *m == id(),
            None if (self.at)(a) => {
                *met = Some(id());
                true
            }
            None => false,
        }
    }
}

/// What a verdict counted, to be taken back when the fault could not be
/// done ([`Faults::unmeet`]).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Met(Option<(usize, String)>);

/// One request, as the faults see it.
#[derive(Debug, Clone, Copy)]
pub struct Asked<'a> {
    pub method: &'a str,
    pub op: &'a str,
    pub bucket: Option<&'a str>,
    pub key: Option<&'a str>,
    pub query: &'a [(String, String)],
    /// Its control body's hash ([`body_hash`]), when it has one.
    pub body_hash: Option<&'a str>,
    pub headers: &'a [(String, String)],
}

impl<'a> Asked<'a> {
    /// A request with nothing but its method, operation and place.
    pub fn new(
        method: &'a str,
        op: &'a str,
        bucket: Option<&'a str>,
        key: Option<&'a str>,
    ) -> Self {
        Asked {
            method,
            op,
            bucket,
            key,
            query: &[],
            body_hash: None,
            headers: &[],
        }
    }
}

/// The answer of a store that deleted none of `keys`: 200, and an `<Error>`
/// for each.
pub fn none_deleted(keys: &[String], code: &str, message: &str) -> String {
    let (code, message) = (crate::xml_text(code), crate::xml_text(message));
    let mut body = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<DeleteResult xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\">",
    );
    for k in keys {
        body.push_str(&format!(
            "<Error><Key>{}</Key><Code>{code}</Code><Message>{message}</Message></Error>",
            crate::xml_text(k)
        ));
    }
    body.push_str("</DeleteResult>");
    body
}

/// A scenario's rules at work in one proxy, with what they have counted.
pub struct Faults {
    pub name: String,
    rules: Vec<Rule>,
    /// Attempts met, by rule and request.
    met: Mutex<HashMap<(usize, String), u32>>,
    /// When the requests of the last second came, by rule, prefix and kind.
    rate: Mutex<HashMap<(usize, String, bool), VecDeque<Instant>>>,
    /// Requests met by each rule with a bound (`most`).
    most: Mutex<HashMap<usize, u32>>,
    /// The keys this run wrote, by bucket, and whether a listing has left
    /// each out yet (a stale listing hides each once).
    written: Mutex<HashMap<(String, String), bool>>,
    /// The places a listing has left an object out of that comes later
    /// ([`place_listed`]).
    late: Mutex<HashSet<String>>,
    /// The objects left out so that are yet to come: bucket, prefix, key.
    coming: Mutex<Vec<(String, String, String)>>,
    /// The objects the program looked at and has not acted on since, each
    /// with the ranges read; and those stored again already.
    looked: Mutex<HashMap<(String, String), HashSet<String>>>,
    others: Mutex<HashSet<(String, String)>>,
    /// The commit each numbered log was told it lost and has not made
    /// since, by family ([`commit_slot`]): a create past it is held.
    owed: Mutex<HashMap<String, u64>>,
    /// The one request refused for good, beside the rules.
    aim: Option<Arc<Aim>>,
}

/// What a listing asks for the first page of: its bucket, prefix and
/// delimiter. None of a listing that goes on from a page or a key (not one
/// that starts after its prefix: that is its start).
fn place_listed(bucket: Option<&str>, query: &[(String, String)]) -> Option<String> {
    let of = |name: &str| {
        let value = query.iter().find(|(k, _)| k == name);
        value.map_or("", |(_, v)| v.as_str())
    };
    let goes_on = ["continuation-token", "start-after", "marker"];
    (goes_on.iter().all(|n| of("prefix").starts_with(of(n)))).then(|| {
        format!(
            "{}/{} {}",
            bucket.unwrap_or(""),
            of("prefix"),
            of("delimiter")
        )
    })
}

fn matches_op(on: &[String], op: &str) -> bool {
    on.is_empty()
        || on.iter().any(|p| match p.strip_suffix('*') {
            Some(start) => op.starts_with(start),
            None => p == op,
        })
}

/// A key's prefix for the rate: the bucket and the key's folder, three
/// levels at most, as the rate finding has it
/// (`sonde_analysis::profile::prefix_of`). S3 partitions by load and tells no one
/// where; the folder is the reading both keep to.
pub fn rate_prefix(bucket: Option<&str>, key: Option<&str>) -> String {
    let b = bucket.unwrap_or("");
    let k = key.unwrap_or("");
    let dir = k.rfind('/').map_or("", |i| &k[..=i]);
    let short: String = dir.split_inclusive('/').take(3).collect();
    match (b.is_empty(), short.is_empty()) {
        (true, true) => "/".into(),
        (true, false) => short,
        _ => format!("{b}/{short}"),
    }
}

impl Faults {
    pub fn new(scenario: &Scenario) -> Self {
        Faults {
            name: scenario.name.clone(),
            rules: scenario.rules.clone(),
            met: Mutex::new(HashMap::new()),
            rate: Mutex::new(HashMap::new()),
            most: Mutex::new(HashMap::new()),
            written: Mutex::new(HashMap::new()),
            late: Mutex::new(HashSet::new()),
            coming: Mutex::new(Vec::new()),
            looked: Mutex::new(HashMap::new()),
            others: Mutex::new(HashSet::new()),
            owed: Mutex::new(HashMap::new()),
            aim: None,
        }
    }

    /// With the request `aim` says refused for good.
    pub fn aimed(mut self, aim: Option<Arc<Aim>>) -> Self {
        self.aim = aim;
        self
    }

    /// The store's answer showed an object at `bucket/key` (a read or a
    /// write answered 2xx, a create the store itself answered 412). A
    /// commit a log was told it lost and that now stands is owed no more,
    /// and the log's next number goes through.
    pub fn stands(&self, bucket: Option<&str>, key: Option<&str>) {
        let Some(slot) = commit_slot(key) else {
            return;
        };
        let mut owed = self.owed.lock();
        let family = commit_family(bucket, key);
        if owed.get(&family) == Some(&slot) {
            owed.remove(&family);
        }
    }

    /// Whether a listing may be left stale: the scenario has the rule.
    fn lists_stale(&self) -> bool {
        self.has(&Effect::StaleList)
    }

    fn has(&self, effect: &Effect) -> bool {
        self.rules.iter().any(|r| r.effect == *effect)
    }

    /// The program was answered a read or a HEAD of an object, all of it or
    /// (`range`) a piece.
    pub fn looked(&self, bucket: Option<&str>, key: Option<&str>, range: Option<&str>) {
        if let (true, Some(b), Some(k)) = (self.has(&Effect::OtherWriter), bucket, key) {
            let mut looked = self.looked.lock();
            let of = looked.entry((b.to_string(), k.to_string())).or_default();
            of.extend(range.map(str::to_string));
        }
    }

    /// The object of the bucket to store again before this request goes on.
    fn another(&self, a: &Asked<'_>) -> Option<String> {
        let (b, k) = (a.bucket?.to_string(), a.key?.to_string());
        let at = (b, k);
        let range = (a.headers.iter()).find(|(n, _)| n.eq_ignore_ascii_case("range"));
        let mut looked = self.looked.lock();
        let acts = match a.op {
            "PutObject" | "CompleteMultipartUpload" | "CopyObject" | "DeleteObject" => true,
            // (another piece of what it read a piece of)
            "GetObject" => looked
                .get(&at)
                .is_some_and(|of| !of.is_empty() && range.is_some_and(|(_, r)| !of.contains(r))),
            _ => false,
        };
        if !acts || looked.remove(&at).is_none() || !self.others.lock().insert(at.clone()) {
            return None;
        }
        Some(at.1)
    }

    /// The object that comes now: its place is read from, or listed again.
    fn comes(&self, a: &Asked<'_>) -> Option<String> {
        let b = a.bucket?;
        let of = |name: &str| a.query.iter().find(|(k, _)| k == name);
        let prefix = of("prefix").map_or("", |(_, v)| v.as_str());
        let mut coming = self.coming.lock();
        let i = coming.iter().position(|(cb, p, k)| {
            cb == b
                && match (a.op, a.key) {
                    ("GetObject", Some(key)) => key != k && key.starts_with(p.as_str()),
                    (op, None) if LISTINGS.contains(&op) => {
                        k.starts_with(prefix) && place_listed(a.bucket, a.query).is_some()
                    }
                    _ => false,
                }
        })?;
        Some(coming.remove(i).2)
    }

    /// The store made a write that a listing will show (`PutObject`,
    /// `CopyObject`, `CompleteMultipartUpload`, answered 2xx).
    pub fn wrote(&self, op: &str, bucket: Option<&str>, key: Option<&str>) {
        if let (true, Some(b), Some(k)) =
            (self.lists_stale() && MAKES_KEY.contains(&op), bucket, key)
        {
            self.written
                .lock()
                .entry((b.to_string(), k.to_string()))
                .or_insert(false);
        }
    }

    /// The store's listing of `bucket` with the keys this run wrote and no
    /// listing has left out yet taken out of it (or, for
    /// [`Effect::LateObject`], the first of its keys), and those keys; None
    /// when it holds none (nothing is changed). The keys are as the listing
    /// writes them, XML-escaped and, with `url`, percent-encoded.
    pub fn hide(
        &self,
        bucket: &str,
        query: &[(String, String)],
        body: &str,
        url: bool,
    ) -> Option<(String, Vec<String>)> {
        let mut written = self.written.lock();
        // (its first object: a folder's marker is none; the only one, left
        // out, would leave a folder with nothing in it)
        let mut first = None;
        let midway = self.has(&Effect::NewFile);
        if let Some(place) = place_listed(Some(bucket), query)
            && (midway || self.has(&Effect::LateObject))
            && body.matches("<Contents>").count() > 1
            && !self.late.lock().contains(&place)
        {
            let mut keys: Vec<String> = (body.split("<Key>").skip(1))
                .filter_map(|k| Some(listed_key(k.split_once("</Key>")?.0, url)))
                .filter(|k| !k.ends_with('/'))
                .collect();
            let at = if midway { keys.len() / 2 } else { 0 };
            first = (at < keys.len()).then(|| keys.swap_remove(at));
            if let Some(k) = &first {
                self.late.lock().insert(place);
                if midway {
                    let prefix = query.iter().find(|(k, _)| k == "prefix");
                    let prefix = prefix.map_or("", |(_, v)| v.as_str());
                    (self.coming.lock()).push((bucket.into(), prefix.into(), k.clone()));
                }
            }
        }
        let mut out = String::with_capacity(body.len());
        let mut hidden = Vec::new();
        let mut rest = body;
        while let Some(start) = rest.find("<Contents>") {
            let Some(len) = rest[start..].find("</Contents>") else {
                break;
            };
            let end = start + len + "</Contents>".len();
            let entry = &rest[start..end];
            let key = entry
                .split_once("<Key>")
                .and_then(|(_, k)| k.split_once("</Key>"))
                .map(|(k, _)| listed_key(k, url));
            out.push_str(&rest[..start]);
            if key.is_some() && key == first {
                hidden.extend(key);
                rest = &rest[end..];
                continue;
            }
            match key.and_then(|k| {
                written
                    .get_mut(&(bucket.to_string(), k.clone()))
                    .map(|h| (k, h))
            }) {
                Some((k, h)) if !*h => {
                    *h = true;
                    hidden.push(k);
                }
                _ => out.push_str(entry),
            }
            rest = &rest[end..];
        }
        out.push_str(rest);
        if hidden.is_empty() {
            return None;
        }
        // ListObjectsV2 counts what it holds
        if let Some((head, tail)) = out.split_once("<KeyCount>")
            && let Some((n, tail)) = tail.split_once("</KeyCount>")
            && let Ok(n) = n.trim().parse::<usize>()
        {
            out = format!(
                "{head}<KeyCount>{}</KeyCount>{tail}",
                n.saturating_sub(hidden.len())
            );
        }
        Some((out, hidden))
    }

    /// What happens to this request: the first rule that matches and still
    /// has attempts to meet.
    pub fn decide(&self, a: &Asked<'_>) -> Option<Verdict> {
        self.decide_at(a, Instant::now())
    }

    /// Takes back an attempt a verdict counted: the fault could not be done.
    pub fn unmeet(&self, met: &Met) {
        if let Some(key) = &met.0
            && let Some(n) = self.met.lock().get_mut(key)
        {
            *n = n.saturating_sub(1);
        }
    }

    fn decide_at(&self, a: &Asked<'_>, now: Instant) -> Option<Verdict> {
        let Asked {
            method,
            op,
            bucket,
            key,
            ..
        } = *a;
        if self.aim.as_ref().is_some_and(|aim| aim.hits(a)) {
            let code = "AccessDenied".to_string();
            return Some(match op {
                "DeleteObjects" => Verdict::DeleteNone { code },
                _ => Verdict::Answer { status: 403, code },
            });
        }
        let condition = condition(a.headers.iter().map(|(k, v)| (k.as_str(), v.as_str())));
        let write = matches!(method, "PUT" | "POST" | "DELETE");
        for (i, r) in self.rules.iter().enumerate() {
            if !matches_op(&r.on, op) {
                continue;
            }
            if !r.prefix.is_empty() && !key.is_some_and(|k| k.starts_with(&r.prefix)) {
                continue;
            }
            if (r.conditional || r.effect == Effect::LostRace) && !(write && condition.is_some()) {
                continue;
            }
            if r.effect == Effect::CutBody && method != "GET" {
                continue;
            }
            if r.effect == Effect::StaleList {
                // counted by key when the listing comes back, not by attempt;
                // only a listing of objects is read (never an object's body)
                let b = bucket.unwrap_or("");
                if method == "GET"
                    && LISTINGS.contains(&op)
                    && self
                        .written
                        .lock()
                        .iter()
                        .any(|((wb, _), hid)| wb == b && !hid)
                {
                    return Some(Verdict::Hide);
                }
                continue;
            }
            if r.effect == Effect::OtherWriter {
                if let Some(key) = self.another(a) {
                    return Some(Verdict::Other { key });
                }
                continue;
            }
            if r.effect == Effect::NewFile
                && let Some(key) = self.comes(a)
            {
                return Some(Verdict::Other { key });
            }
            if matches!(r.effect, Effect::LateObject | Effect::NewFile) {
                let place = place_listed(bucket, a.query);
                if method == "GET"
                    && LISTINGS.contains(&op)
                    && place.is_some_and(|p| !self.late.lock().contains(&p))
                {
                    return Some(Verdict::Hide);
                }
                continue;
            }
            if r.most > 0 && self.most.lock().get(&i).is_some_and(|n| *n >= r.most) {
                continue;
            }
            let lost = Verdict::Answer {
                status: 412,
                code: "PreconditionFailed".into(),
            };
            // a create past the number its log was told it lost, which no
            // one made: sent on, it would leave the log a gap (the lost
            // write is in no store). Held, as lost as the one before it
            if r.effect == Effect::LostRace
                && condition == Some(Condition::Create)
                && let Some(slot) = commit_slot(key)
                && self
                    .owed
                    .lock()
                    .get(&commit_family(bucket, key))
                    .is_some_and(|n| slot > *n)
            {
                return Some(lost);
            }
            if let Effect::Rate { reads, writes } = r.effect {
                let read = method == "GET" || method == "HEAD";
                let limit = if read { reads } else { writes };
                let mut rate = self.rate.lock();
                let recent = rate.entry((i, rate_prefix(bucket, key), read)).or_default();
                // the second that ends now, not the clock's: a burst across
                // a second's edge is one burst
                while recent
                    .front()
                    .is_some_and(|t| now.duration_since(*t) >= Duration::from_secs(1))
                {
                    recent.pop_front();
                }
                if recent.len() >= limit as usize {
                    return Some(Verdict::Answer {
                        status: 503,
                        code: "SlowDown".into(),
                    });
                }
                recent.push_back(now);
                continue;
            }
            let mut counted = Met(None);
            if r.times > 0 {
                // a lost race is counted by commit: the next number in the
                // log is this commit's retry
                let id = if r.effect == Effect::LostRace {
                    commit_family(bucket, key)
                } else {
                    identity(method, op, bucket, key, a.query, a.body_hash)
                };
                let mut met = self.met.lock();
                let n = met.entry((i, id.clone())).or_insert(0);
                if *n >= r.times {
                    continue;
                }
                *n += 1;
                if r.effect == Effect::LostRace
                    && condition == Some(Condition::Create)
                    && let Some(slot) = commit_slot(key)
                {
                    self.owed.lock().insert(id.clone(), slot);
                }
                counted = Met(Some((i, id)));
            }
            if r.most > 0 {
                let mut most = self.most.lock();
                let count = most.entry(i).or_insert(0);
                if *count >= r.most {
                    drop(most);
                    if let Some(key) = counted.0 {
                        let mut met = self.met.lock();
                        if let Some(n) = met.get_mut(&key) {
                            *n = n.saturating_sub(1);
                        }
                    }
                    continue;
                }
                *count += 1;
            }
            return Some(match &r.effect {
                Effect::Status { status, code } => Verdict::Answer {
                    status: *status,
                    code: code.clone(),
                },
                Effect::LostAnswer => Verdict::LoseAnswer,
                Effect::Delay { ms } => Verdict::Wait(Duration::from_millis(*ms)),
                Effect::CutBody => Verdict::CutBody { met: counted },
                Effect::LostRace => lost,
                Effect::Rate { .. }
                | Effect::StaleList
                | Effect::LateObject
                | Effect::OtherWriter
                | Effect::NewFile => {
                    unreachable!("handled above")
                }
            });
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_request_aimed_at_is_refused_each_time_and_no_other_is() {
        let seen = std::sync::atomic::AtomicUsize::new(0);
        let aim = Arc::new(Aim::new(move |a| {
            a.op == "PutObject" && seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 1
        }));
        let f = Faults::new(&data_scenario(DENIED).unwrap()).aimed(Some(aim.clone()));
        let ask = |op, key| f.decide(&Asked::new("PUT", op, Some("b"), Some(key)));
        assert_eq!(ask("PutObject", "a"), None);
        assert!(!aim.met());
        let refused = Some(Verdict::Answer {
            status: 403,
            code: "AccessDenied".into(),
        });
        assert_eq!(ask("PutObject", "b"), refused);
        assert!(aim.met());
        // a third request is another's; the one refused is refused again
        assert_eq!(ask("PutObject", "c"), None);
        assert_eq!(ask("PutObject", "b"), refused);
        let all = Faults::new(&data_scenario(DENIED).unwrap())
            .aimed(Some(Arc::new(Aim::new(|a| a.op == "DeleteObjects"))));
        let v = all.decide(&Asked::new("POST", "DeleteObjects", Some("b"), None));
        assert!(matches!(v, Some(Verdict::DeleteNone { .. })));
        let body = none_deleted(&["a&b".into(), "c".into()], "AccessDenied", "no");
        assert_eq!(body.matches("<Error>").count(), 2);
        assert!(body.contains("<Key>a&amp;b</Key>"));
    }

    #[test]
    fn a_late_object_is_left_out_of_the_first_listing_of_its_place_alone() {
        let f = Faults::new(&scenario("late-object").unwrap());
        let entry = |k: &str| format!("<Contents><Key>{k}</Key></Contents>");
        let page = |keys: &[&str]| keys.iter().map(|k| entry(k)).collect::<String>();
        let q = |prefix: &str, after: &str| {
            let of = |(k, v): (&str, &str)| (k.to_string(), v.to_string());
            vec![of(("prefix", prefix)), of(("start-after", after))]
        };
        let asked = |query: &[(String, String)]| {
            f.decide(&Asked {
                query,
                ..Asked::new("GET", "ListObjectsV2", Some("b"), None)
            })
        };
        let (first, after) = (q("in/", ""), q("in/", "in/2"));
        // one object alone is no listing to go on from; a folder's marker is
        // no object
        assert_eq!(asked(&first), Some(Verdict::Hide));
        assert!(f.hide("b", &first, &page(&["in/1"]), false).is_none());
        let shown = page(&["in/", "in/1", "in/2"]);
        let (text, hidden) = f.hide("b", &first, &shown, false).unwrap();
        assert_eq!(
            (text, hidden),
            (page(&["in/", "in/2"]), vec!["in/1".into()])
        );
        // once a place; a listing that goes on is none
        assert_eq!(asked(&first), None);
        assert!(f.hide("b", &first, &shown, false).is_none());
        assert_eq!(asked(&q("out/", "out/1")), None);
        assert!(f.hide("b", &after, &shown, false).is_none());
        assert_eq!(asked(&q("out/", "out/")), Some(Verdict::Hide));
    }

    #[test]
    fn another_writer_comes_between_a_look_and_what_goes_by_it_once_a_key() {
        let f = Faults::new(&scenario("other-writer").unwrap());
        let sent = |method: &str, op: &str, key: &str, range: Option<&str>| {
            let headers: Vec<(String, String)> = range
                .iter()
                .map(|r| ("Range".into(), r.to_string()))
                .collect();
            let v = f.decide(&Asked {
                headers: &headers,
                ..Asked::new(method, op, Some("b"), Some(key))
            });
            if method == "GET" {
                f.looked(Some("b"), Some(key), range);
            }
            v
        };
        let other = |key: &str| Some(Verdict::Other { key: key.into() });
        // written with no look, looked at and written, and written again
        assert_eq!(sent("PUT", "PutObject", "a", None), None);
        assert_eq!(sent("GET", "GetObject", "a", None), None);
        assert_eq!(sent("PUT", "PutObject", "a", None), other("a"));
        assert_eq!(sent("GET", "GetObject", "a", None), None);
        assert_eq!(sent("PUT", "PutObject", "a", None), None);
        // another piece of it; the same one again is none
        assert_eq!(sent("GET", "GetObject", "c", Some("bytes=0-9")), None);
        assert_eq!(sent("GET", "GetObject", "c", Some("bytes=0-9")), None);
        assert_eq!(
            sent("GET", "GetObject", "c", Some("bytes=10-19")),
            other("c")
        );
    }

    #[test]
    fn a_new_file_comes_once_its_place_is_read_from() {
        let f = Faults::new(&scenario("new-file").unwrap());
        let query = vec![("prefix".to_string(), "in/".to_string())];
        let ask = |op: &str, key: Option<&str>, query: &[(String, String)]| {
            f.decide(&Asked {
                query,
                ..Asked::new("GET", op, Some("b"), key)
            })
        };
        let page: String = (1..4)
            .map(|n| format!("<Contents><Key>in/{n}</Key></Contents>"))
            .collect();
        assert_eq!(ask("ListObjectsV2", None, &query), Some(Verdict::Hide));
        let (_, hidden) = f.hide("b", &query, &page, false).unwrap();
        assert_eq!(hidden, ["in/2"]);
        assert_eq!(ask("GetObject", Some("out/1"), &[]), None);
        let comes = Some(Verdict::Other { key: "in/2".into() });
        assert_eq!(ask("GetObject", Some("in/1"), &[]), comes);
        assert_eq!(ask("ListObjectsV2", None, &query), None);
    }

    #[test]
    fn a_built_in_scenario_is_pressed_harder_by_a_count_after_its_name() {
        let plain = scenario_asked("slowdown").unwrap().unwrap();
        assert_eq!(plain, scenario("slowdown").unwrap());
        assert_eq!(pressed(&plain), None);
        assert_eq!(scenario_asked("slowdown:1").unwrap().unwrap(), plain);
        let hard = scenario_asked("error:3").unwrap().unwrap();
        assert_eq!(hard.name, "error", "its name, and its run's place, stay");
        assert_eq!(hard.rules[0].times, 3);
        assert_eq!(
            hard.about,
            "500 InternalError on each distinct request's first 3 attempts"
        );
        assert_eq!(pressed(&hard), Some(3));
        assert_eq!(scenario_asked("nope").unwrap(), None);
        assert_eq!(scenario_asked("nope:2").unwrap(), None);
        for spec in ["slowdown:0", "slowdown:6", "slowdown:", "slowdown:two"] {
            let e = scenario_asked(spec).unwrap_err();
            assert!(e.contains("a count from 1 to 5"), "{e}");
        }
        // the others have no one number: said, not guessed
        for spec in ["lost-race:2", "cut-body:2", "slow:2", "s3-limits:2"] {
            let e = scenario_asked(spec).unwrap_err();
            assert!(e.contains("only slowdown and error"), "{e}");
        }
        // three attempts in a row fail, the fourth is let through
        let f = Faults::new(&hard);
        let met = |f: &Faults| {
            f.decide(&Asked::new("GET", "GetObject", Some("b"), Some("k")))
                .is_some()
        };
        assert_eq!(
            [met(&f), met(&f), met(&f), met(&f)],
            [true, true, true, false]
        );
    }

    fn decide(f: &Faults, method: &str, op: &str, key: &str) -> Option<Verdict> {
        f.decide(&Asked::new(method, op, Some("b"), Some(key)))
    }

    #[test]
    fn each_requests_first_attempt_fails_and_its_retry_passes() {
        let f = Faults::new(&scenario("slowdown").unwrap());
        let slow = Some(Verdict::Answer {
            status: 503,
            code: "SlowDown".into(),
        });
        assert_eq!(decide(&f, "PUT", "PutObject", "a"), slow);
        assert_eq!(decide(&f, "PUT", "PutObject", "a"), None, "the retry");
        // another request, whenever it arrives, meets it once too
        assert_eq!(decide(&f, "PUT", "PutObject", "b"), slow);
        assert_eq!(decide(&f, "GET", "GetObject", "a"), slow);
        assert_eq!(decide(&f, "GET", "GetObject", "a"), None);
    }

    #[test]
    fn parts_of_one_upload_are_requests_of_their_own() {
        let f = Faults::new(&scenario("error").unwrap());
        let part = |n: &str| {
            f.decide(&Asked {
                query: &[
                    ("partNumber".into(), n.into()),
                    ("uploadId".into(), "u".into()),
                ],
                ..Asked::new("PUT", "UploadPart", Some("b"), Some("k"))
            })
        };
        assert!(part("1").is_some() && part("2").is_some());
        assert!(part("1").is_none() && part("2").is_none());
    }

    #[test]
    fn a_rule_is_for_its_operations_and_its_prefix() {
        let f = Faults::new(&Scenario {
            name: "t".into(),
            about: String::new(),
            rules: vec![Rule {
                on: vec!["Put*".into()],
                prefix: "wal/".into(),
                effect: Effect::LostAnswer,
                times: 0,
                conditional: false,
                most: 0,
            }],
        });
        assert_eq!(
            decide(&f, "PUT", "PutObject", "wal/1"),
            Some(Verdict::LoseAnswer)
        );
        assert_eq!(
            decide(&f, "PUT", "PutObject", "wal/1"),
            Some(Verdict::LoseAnswer)
        );
        assert_eq!(decide(&f, "PUT", "PutObject", "sst/1"), None);
        assert_eq!(decide(&f, "GET", "GetObject", "wal/1"), None);
    }

    #[test]
    fn past_a_prefixes_rate_the_answer_is_slow_down() {
        let f = Faults::new(&Scenario {
            name: "t".into(),
            about: String::new(),
            rules: vec![rule(
                &[],
                Effect::Rate {
                    reads: 2,
                    writes: 1,
                },
                0,
            )],
        });
        assert_eq!(decide(&f, "GET", "GetObject", "p/a"), None);
        assert_eq!(decide(&f, "GET", "GetObject", "p/b"), None);
        assert!(decide(&f, "GET", "GetObject", "p/c").is_some());
        assert_eq!(
            decide(&f, "GET", "GetObject", "q/a"),
            None,
            "another prefix"
        );
        assert_eq!(
            decide(&f, "PUT", "PutObject", "p/a"),
            None,
            "writes have their own"
        );
        assert!(decide(&f, "PUT", "PutObject", "p/b").is_some());
    }

    #[test]
    fn two_batches_of_deletes_and_two_pages_of_a_listing_are_requests_of_their_own() {
        let f = Faults::new(&scenario("slowdown").unwrap());
        let batch = |body: &str| {
            f.decide(&Asked {
                query: &[("delete".into(), String::new())],
                body_hash: Some(&body_hash(body.as_bytes())),
                ..Asked::new("POST", "DeleteObjects", Some("b"), None)
            })
        };
        assert!(batch("<Delete>a</Delete>").is_some());
        assert!(
            batch("<Delete>b</Delete>").is_some(),
            "the second batch is not the first one's retry"
        );
        assert!(batch("<Delete>a</Delete>").is_none(), "its retry is");
        let page = |q: &[(&str, &str)]| {
            let q: Vec<(String, String)> = q
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect();
            f.decide(&Asked {
                query: &q,
                ..Asked::new("GET", "ListObjectsV2", Some("b"), None)
            })
        };
        assert!(page(&[("list-type", "2"), ("prefix", "p/")]).is_some());
        for marker in ["start-after", "key-marker", "marker", "continuation-token"] {
            assert!(
                page(&[("list-type", "2"), ("prefix", "p/"), (marker, "k9")]).is_some(),
                "a page by {marker} is another request"
            );
        }
        assert!(page(&[("list-type", "2"), ("prefix", "p/"), ("delimiter", "/")]).is_some());
        // the order of the query is not the request
        assert!(page(&[("prefix", "p/"), ("list-type", "2")]).is_none());
    }

    #[test]
    fn a_record_is_named_as_the_fault_named_its_request() {
        let mut r = reqlog::Record {
            method: "POST".into(),
            kind: "DeleteObjects".into(),
            bucket: Some("b".into()),
            rare: reqlog::Rare {
                request_body: Some("cut and redac…".into()),
                ..Default::default()
            }
            .into(),
            lists: reqlog::Lists {
                query: vec![("delete".into(), "".into())],
                ..Default::default()
            }
            .into(),
            ..Default::default()
        };
        let sent = body_hash(b"<Delete>the whole of it</Delete>");
        r.lists_mut()
            .request_headers
            .push(reqlog::Header::new(BODY_HASH_HEADER, &sent));
        assert_eq!(
            identity_of(&r),
            identity(
                "POST",
                "DeleteObjects",
                Some("b"),
                None,
                r.query(),
                Some(&sent)
            )
        );
        // a key's request is its key: the body (a part's ETags) is not its name
        r.key = Some("k".into());
        assert!(!identity_of(&r).contains(&sent));
    }

    #[test]
    fn the_rate_is_of_the_second_that_ends_now_and_of_the_findings_prefix() {
        let f = Faults::new(&Scenario {
            name: "t".into(),
            about: String::new(),
            rules: vec![rule(
                &[],
                Effect::Rate {
                    reads: 2,
                    writes: 2,
                },
                0,
            )],
        });
        let t0 = Instant::now();
        let at = |ms: u64, key: &str| {
            f.decide_at(
                &Asked::new("GET", "GetObject", Some("b"), Some(key)),
                t0 + Duration::from_millis(ms),
            )
        };
        // two at the end of one clock second, two at the start of the next:
        // four within 200 ms is past two a second
        assert_eq!(at(900, "p/a"), None);
        assert_eq!(at(950, "p/b"), None);
        assert!(at(1050, "p/c").is_some(), "a fixed window would let it by");
        assert!(at(1899, "p/d").is_some());
        assert_eq!(at(1901, "p/e"), None, "the first has left the second");
        // the prefix is the finding's (the analysis's prefix_of): three
        // levels of folder at most
        assert_eq!(
            rate_prefix(Some("b"), Some("a/b/c/d/e.parquet")),
            "b/a/b/c/"
        );
        assert_eq!(rate_prefix(Some("b"), Some("a/b/c/d/e")), "b/a/b/c/");
        assert_eq!(rate_prefix(Some("b"), Some("top")), "b/");
    }

    #[test]
    fn a_stale_listing_leaves_out_each_key_this_run_wrote_once() {
        let f = Faults::new(&scenario("stale-list").unwrap());
        let list = || {
            f.decide(&Asked {
                query: &[("list-type".into(), "2".into())],
                ..Asked::new("GET", "ListObjectsV2", Some("b"), None)
            })
        };
        // nothing written yet: the store's own listing
        assert_eq!(list(), None);
        f.wrote("PutObject", Some("b"), Some("out/a&b 1"));
        f.wrote("GetObject", Some("b"), Some("out/read"));
        f.wrote("PutObject", Some("other"), Some("out/x"));
        assert_eq!(list(), Some(Verdict::Hide));
        let body = "<ListBucketResult><KeyCount>3</KeyCount>\
            <Contents><Key>out/a&amp;b 1</Key><Size>1</Size></Contents>\
            <Contents><Key>out/old</Key><Size>1</Size></Contents>\
            <Contents><Key>out/x</Key><Size>1</Size></Contents>\
            </ListBucketResult>";
        let (stale, hidden) = f.hide("b", &[], body, false).unwrap();
        assert_eq!(hidden, ["out/a&b 1"]);
        assert!(stale.contains("<KeyCount>2</KeyCount>"), "{stale}");
        assert!(
            !stale.contains("a&amp;b") && stale.contains("out/old"),
            "{stale}"
        );
        assert!(stale.contains("<Key>out/x</Key>"), "another bucket's key");
        // once: the next listing shows it, and is not met
        assert_eq!(f.hide("b", &[], body, false), None);
        assert_eq!(list(), None);
        // a listing that encodes its keys
        f.wrote("CompleteMultipartUpload", Some("b"), Some("out/a b"));
        let body = "<ListBucketResult><Contents><Key>out/a+b</Key></Contents></ListBucketResult>";
        assert_eq!(f.hide("b", &[], body, true).unwrap().1, ["out/a b"]);
        assert_eq!(parse_effect("stale-list").unwrap(), Effect::StaleList);
        // a project's, on every operation: still only a listing is read
        let own = Faults::new(&project_scenario("lag", "stale-list", &[], "", None).unwrap());
        own.wrote("PutObject", Some("b"), Some("k"));
        assert_eq!(decide(&own, "GET", "GetObject", "k"), None);
        assert_eq!(
            own.decide(&Asked::new("GET", "ListObjects", Some("b"), None)),
            Some(Verdict::Hide)
        );
    }

    #[test]
    fn a_stall_is_a_delay_of_five_seconds_or_more_and_holds_the_first_download_only() {
        let s = scenario("slow-first-byte").unwrap();
        assert_eq!(stall_of(&s), Some(FIRST_BYTE_MS));
        assert_eq!(stall_of(&scenario("slow").unwrap()), None);
        let f = Faults::new(&s);
        std::assert_matches!(decide(&f, "GET", "GetObject", "a"), Some(Verdict::Wait(_)));
        assert_eq!(decide(&f, "GET", "GetObject", "a"), None, "its retry");
        assert_eq!(
            decide(&f, "GET", "GetObject", "b"),
            None,
            "one stall in all"
        );
        assert_eq!(decide(&f, "PUT", "PutObject", "c"), None);
        // the others: a skewed clock answered as S3 does, and a completion
        // that is made and its answer lost
        let f = Faults::new(&scenario("skew").unwrap());
        assert_eq!(
            decide(&f, "PUT", "PutObject", "a"),
            Some(Verdict::Answer {
                status: 403,
                code: "RequestTimeTooSkewed".into()
            })
        );
        let f = Faults::new(&scenario("complete-500").unwrap());
        assert_eq!(decide(&f, "PUT", "PutObject", "a"), None);
        assert_eq!(
            decide(&f, "POST", "CompleteMultipartUpload", "a"),
            Some(Verdict::LoseAnswer)
        );
    }

    #[test]
    fn an_operation_name_is_one_a_request_can_have() {
        assert!(known_operation("PutObject") && known_operation("Put*"));
        assert!(known_operation("GetBucketLifecycleConfiguration"));
        assert!(known_operation("DeleteObjects") && known_operation("ListObjectsV2"));
        assert!(!known_operation("PutObjekt") && !known_operation("Putt*"));
        assert!(!known_operation(""));
    }

    #[test]
    fn faults_as_written() {
        assert_eq!(
            parse_effect("503 SlowDown").unwrap(),
            status(503, "SlowDown")
        );
        assert_eq!(parse_effect("500").unwrap(), status(500, "InternalError"));
        assert_eq!(parse_effect("lost-answer").unwrap(), Effect::LostAnswer);
        assert_eq!(
            parse_effect("delay 200ms").unwrap(),
            Effect::Delay { ms: 200 }
        );
        assert_eq!(
            parse_effect("delay 2s").unwrap(),
            Effect::Delay { ms: 2000 }
        );
        assert!(parse_effect("200").is_err());
        assert!(parse_effect("delay").is_err());
        assert!(parse_effect("explode").is_err());
        assert_eq!(parse_effect("cut-body").unwrap(), Effect::CutBody);
        assert_eq!(parse_effect("lost-race").unwrap(), Effect::LostRace);
        // a code is one word: nothing is dropped in silence
        let e = parse_effect("503 Slow Down extra").unwrap_err();
        assert!(e.contains("one word too many"), "{e}");
        assert!(parse_effect("503 Slow Down").is_err());
        assert!(parse_effect("lost-answer twice").is_err());
        assert!(parse_effect("delay 200ms more").is_err());
        // a code is S3's kind of word: letters and digits
        for bad in ["503 Slow<Down>", "503 a&b", "503 Slow-Down", "503 Ünicode"] {
            let e = parse_effect(bad).unwrap_err();
            assert!(e.contains("letters and digits"), "{e}");
        }
        assert_eq!(
            parse_effect("503 SlowDown2").unwrap(),
            Effect::Status {
                status: 503,
                code: "SlowDown2".into()
            }
        );
    }

    #[test]
    fn a_projects_scenario_is_checked_in_one_place() {
        let made = |name: &str, fault: &str, on: &[&str]| {
            let on: Vec<String> = on.iter().map(|s| s.to_string()).collect();
            project_scenario(name, fault, &on, "", None)
        };
        let s = made("flaky", "503 SlowDown", &["Put*"]).unwrap();
        assert_eq!(
            (s.about.as_str(), s.rules[0].times),
            ("503 SlowDown on Put*", 1)
        );
        assert_eq!(made("lag", "delay 2s", &[]).unwrap().rules[0].times, 0);
        for (name, fault, on, says) in [
            ("clean", "500", &[][..], "the run without faults"),
            ("lean", "500", &[], "part of clean"),
            ("Clean", "500", &[], "part of clean"),
            ("le-an", "500", &[], "part of clean"),
            ("slowdown", "500", &[], "one of sonde's own"),
            ("a b", "500", &[], "letters, digits"),
            ("x", "503 Slow Down", &[], "one word too many"),
            ("x", "500", &["PutObjekt"], "PutObjekt"),
        ] {
            let e = made(name, fault, on).unwrap_err();
            assert!(e.contains(says), "{e}");
        }
        let twice = project_scenarios([made("b", "500", &[]), made("b", "503", &[])]);
        assert_eq!(twice.unwrap_err(), "scenario b: named twice");
    }

    #[test]
    fn a_body_is_cut_at_its_half_and_a_small_one_not_at_all() {
        assert_eq!(cut_at(1000), Some(500));
        assert_eq!(cut_at(CUT_MIN), Some(CUT_MIN / 2));
        assert_eq!(cut_at(CUT_MIN - 1), None);
        assert_eq!(cut_at(0), None);
        // a download is cut once, whatever range it asks for next: the
        // range is no part of its name, or the resume would be cut again
        let f = Faults::new(&scenario("cut-body").unwrap());
        let get = |range: &str| {
            let h = [("range".to_string(), range.to_string())];
            f.decide(&Asked {
                headers: &h,
                ..Asked::new("GET", "GetObject", Some("b"), Some("k"))
            })
        };
        let first = get("bytes=0-");
        std::assert_matches!(first, Some(Verdict::CutBody { .. }));
        assert_eq!(get("bytes=500-"), None, "the resume");
        // a cut that could not be made is taken back
        if let Some(Verdict::CutBody { met }) = first {
            f.unmeet(&met);
        }
        assert!(get("bytes=0-").is_some());
        assert_eq!(decide(&f, "HEAD", "HeadObject", "k"), None);
        assert_eq!(decide(&f, "PUT", "PutObject", "k"), None);
    }

    #[test]
    fn a_race_is_lost_once_for_each_commit_not_for_each_key() {
        let f = Faults::new(&scenario("lost-race").unwrap());
        let put = |key: &str, header: Option<(&str, &str)>| {
            let h: Vec<(String, String)> = header
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect();
            f.decide(&Asked {
                headers: &h,
                ..Asked::new("PUT", "PutObject", Some("b"), Some(key))
            })
        };
        let create = Some(("If-None-Match", "*"));
        // a write without a condition races no one
        assert_eq!(put("t/_delta_log/00000000000000000001.json", None), None);
        let lost = Some(Verdict::Answer {
            status: 412,
            code: "PreconditionFailed".into(),
        });
        assert_eq!(put("t/_delta_log/00000000000000000001.json", create), lost);
        // the next number is held while the lost one stands nowhere: sent
        // on, it would leave the log a gap
        assert_eq!(put("t/_delta_log/00000000000000000002.json", create), lost);
        assert_eq!(put("t/_delta_log/00000000000000000002.json", create), lost);
        // the lost number again is that commit's retry
        assert_eq!(put("t/_delta_log/00000000000000000001.json", create), None);
        f.stands(Some("b"), Some("t/_delta_log/00000000000000000001.json"));
        // and once it stands, the log goes on: one race lost for the log
        assert_eq!(put("t/_delta_log/00000000000000000002.json", create), None);
        // another table's log is another commit; a commit the store shows
        // to stand (another writer's, read back) is stepped past
        let other = "u/_delta_log/00000000000000000001.json";
        assert_eq!(put(other, create), lost);
        f.stands(Some("b"), Some(other));
        assert_eq!(put("u/_delta_log/00000000000000000002.json", create), None);
        // a SlateDB WAL writer steps past a taken number by design, and a
        // Hudi writer starts another instant: the next key is the retry
        assert_eq!(put("db/wal/00000000000000000007.sst", create), lost);
        assert_eq!(put("db/wal/00000000000000000008.sst", create), None);
        assert_eq!(put("h/.hoodie/20240101120000000.commit", create), lost);
        assert_eq!(put("h/.hoodie/20240101120500000.commit", create), None);
        // If-Match is answered without being sent on, and once for its key
        let swap = put("lock", Some(("if-match", "\"abc\"")));
        assert_eq!(swap, lost);
        assert_eq!(put("lock", Some(("if-match", "\"abc\""))), None);
        // If-None-Match with an ETag is a read's condition, not a create
        assert_eq!(put("other", Some(("if-none-match", "\"abc\""))), None);
    }

    #[test]
    fn a_commit_is_named_by_its_tables_log_whatever_its_number() {
        let fam = |k: &str| commit_family(Some("b"), Some(k));
        assert_eq!(
            fam("db/manifest/00000000000000000003.manifest"),
            fam("db/manifest/00000000000000000004.manifest")
        );
        assert_ne!(
            fam("db/manifest/00000000000000000003.manifest"),
            fam("db/wal/00000000000000000003.sst")
        );
        assert_eq!(
            fam("t/metadata/00003-6a1f.metadata.json"),
            fam("t/metadata/00004-77b2.metadata.json")
        );
        // Lance counts down from u64's end
        assert_eq!(
            fam("d.lance/_versions/18446744073709551613.manifest"),
            fam("d.lance/_versions/18446744073709551612.manifest")
        );
        assert_ne!(fam("a/_delta_log/00000000000000000001.json"), fam("a/x"));
        // Paimon: snapshots are one log and schemas another; a manifest
        // (named by a UUID) and the LATEST hint are keys of their own
        assert_eq!(fam("p/snapshot/snapshot-3"), fam("p/snapshot/snapshot-4"));
        assert_ne!(fam("p/snapshot/snapshot-3"), fam("p/schema/schema-3"));
        assert_eq!(fam("p/schema/schema-0"), fam("p/schema/schema-1"));
        assert!(is_log(Some("p/snapshot/snapshot-3")));
        for own in [
            "p/snapshot/LATEST",
            "p/snapshot/EARLIEST",
            "p/manifest/manifest-6a1f-0",
            "p/manifest/manifest-list-6a1f-0",
        ] {
            assert!(!is_log(Some(own)), "{own}");
        }
        // Hudi: a timeline's instants, whatever their state, 0.x and 1.x;
        // the metadata table's timeline is its own
        assert_eq!(
            fam("h/.hoodie/20240101120000000.commit"),
            fam("h/.hoodie/20240101120500000.deltacommit.requested")
        );
        assert_eq!(
            fam("h/.hoodie/20240101120000000.replacecommit.inflight"),
            fam("h/.hoodie/20240101120000000.inflight")
        );
        assert_eq!(
            fam("h/.hoodie/timeline/20240101120000000_20240101120003000.commit"),
            fam("h/.hoodie/timeline/20240101120500000.deltacommit.requested")
        );
        assert_ne!(
            fam("h/.hoodie/20240101120000000.commit"),
            fam("h/.hoodie/metadata/.hoodie/20240101120000000.deltacommit")
        );
        let v1 = "h/.hoodie/timeline/20240101120000000_20240101120003000.commit";
        assert!(is_log(Some(v1)));
        assert!(!is_log(Some("h/.hoodie/hoodie.properties")));
        // the commits numbered in a row, and the ones that are not
        let slot = |k: &str| commit_slot(Some(k));
        assert_eq!(slot("a/_delta_log/00000000000000000007.json"), Some(7));
        assert_eq!(slot("p/snapshot/snapshot-3"), Some(3));
        let lance = "d.lance/_versions/18446744073709551613.manifest";
        assert_eq!(slot(lance), Some(2));
        assert_eq!(slot("db/wal/00000000000000000007.sst"), None);
        assert_eq!(slot("h/.hoodie/20240101120000000.commit"), None);
        assert_eq!(slot("lock"), None);
        assert_ne!(fam("lock-a"), fam("lock-b"));
    }
}
