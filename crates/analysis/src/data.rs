//! What a program leaves in the store, held against what its clean run
//! leaves: the trials of the data (`crash`, `two-copies`).
//!
//! Every other trial asks whether a program's requests came through a fault.
//! These ask what matters after: are the objects there, are they the same,
//! are there more. The state is followed from the requests (each key to its
//! last change the store made), and a key's content is told by its ETag, or,
//! for a small object of text, by its text without the run's own name, its
//! ids and its times (a manifest names its run's keys).
//!
//! What a program writes otherwise each run (a time in a row, a random
//! sample) is no error: two clean runs say what is the same from run to run
//! ([`Baseline`]), and only that is held against a trial's.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use reqlog::Record;
use serde::{Deserialize, Serialize};

use crate::phrase::p;
use crate::trial::{Said, Standing, Trial, TrialFinding, Where, where_of};

/// The largest object read to compare its text, and how many of a run's are.
pub const TEXT_MAX: u64 = 256 << 10;
pub const TEXTS: usize = 500;

/// [`Object::text`] of one that is no small text, where the clean runs'
/// was: no text's.
pub const NO_TEXT: u64 = u64::MAX;

/// How many writes a crash is tried after unless asked for more
/// (`--trial=crash:20`), and the most that may be asked for.
pub const TRIES: usize = 8;
pub const TRIES_MAX: usize = 100;

/// An object a run leaves.
#[derive(Debug, Clone, PartialEq)]
pub struct Object {
    pub bucket: String,
    pub key: String,
    /// None where its writes overlapped or its answer did not say: the
    /// store is asked.
    pub etag: Option<String>,
    pub size: Option<u64>,
    /// [`text_of`], as a hash.
    pub text: Option<u64>,
    /// [`unordered_of`]: its text whatever the order it was put together in.
    pub unordered: Option<u64>,
    /// The write that left it.
    pub by: Where,
}

/// What a run leaves, and the name its place has (`{trial}`).
#[derive(Debug, Clone, Default)]
pub struct State {
    pub name: String,
    pub objects: Vec<Object>,
    /// Batches of deletes not kept whole: what they took is not known.
    pub unknown: bool,
}

/// Whether a request changes what is stored when the store makes it.
pub fn changes(r: &Record) -> bool {
    matches!(
        r.kind.as_str(),
        "PutObject"
            | "CopyObject"
            | "CompleteMultipartUpload"
            | "RenameObject"
            | "DeleteObject"
            | "DeleteObjects"
    )
}

/// What `records` leave under the name `name`: of the objects they wrote.
pub fn state(name: &str, records: &[Record]) -> State {
    let mut out = State {
        name: name.into(),
        ..State::default()
    };
    // (a write is made about when it is answered)
    let mut made: Vec<&Record> = records
        .iter()
        .filter(|r| changes(r) && crate::left::made(r))
        .collect();
    made.sort_by_key(|r| (crate::profile::end_us(r), r.id));
    // each key's last change, and when it ended: one that began before that
    // may be the one that stands
    let mut keys: BTreeMap<(String, String), (Option<Object>, i64)> = BTreeMap::new();
    for r in made {
        let Some(b) = r.bucket.as_deref() else {
            continue;
        };
        let (start, end) = (crate::profile::start_us(r), crate::profile::end_us(r));
        match (r.kind.as_str(), r.key.as_deref()) {
            ("DeleteObjects", _) => {
                let rare = r.rare();
                let failed = r.not_deleted();
                match rare.request_body.as_deref() {
                    Some(doc) if !rare.request_body_truncated && !failed.unnamed => {
                        for (key, version) in reqlog::deleted_objects(doc) {
                            if version.is_none() && !failed.stands(&key) {
                                keys.insert((b.into(), key), (None, end));
                            }
                        }
                    }
                    _ => out.unknown = true,
                }
            }
            ("DeleteObject", Some(k)) => {
                if !r.query().iter().any(|(q, _)| q == "versionId") {
                    keys.insert((b.into(), k.into()), (None, end));
                }
            }
            (kind, Some(k)) => {
                if let Some(from) = crate::stored::rename_source(r) {
                    keys.insert(from, (None, end));
                }
                let at = (b.to_string(), k.to_string());
                let alone = keys.get(&at).is_none_or(|(_, before)| *before <= start);
                let object = Object {
                    bucket: b.into(),
                    key: k.into(),
                    etag: (alone && kind == "PutObject")
                        .then(|| crate::episode::response_header(r, "etag"))
                        .flatten()
                        .map(str::to_string),
                    size: (kind == "PutObject")
                        .then(|| r.request_bytes.get())
                        .flatten(),
                    text: None,
                    unordered: None,
                    by: where_of(r),
                };
                keys.insert(at, (Some(object), end));
            }
            _ => {}
        }
    }
    out.objects = keys.into_values().filter_map(|(o, _)| o).collect();
    out
}

/// A small object's text as two runs of a program write it alike: the names
/// of its runs' places, its ids and its times taken out, its numbers kept
/// (a total is what is looked for). A hash; none for bytes that are no text.
pub fn text_of(body: &[u8], names: &[&str]) -> Option<u64> {
    let text = std::str::from_utf8(body).ok()?;
    Some(hash_of(&steady(&crate::left::trial_names(text, names))))
}

/// [`text_of`], whatever the order its parts came in: a JSON object's
/// members, a list's items and a text's lines sorted. Threads that each add
/// their row put them down in the order they are done, another each run.
pub fn unordered_of(body: &[u8], names: &[&str]) -> Option<u64> {
    fn sorted(mut parts: Vec<String>, ends: [char; 2]) -> String {
        parts.sort_unstable();
        format!("{}{}{}", ends[0], parts.join(","), ends[1])
    }
    fn said(v: &serde_json::Value) -> String {
        use serde_json::Value;
        match v {
            Value::Object(o) => sorted(
                o.iter()
                    .map(|(k, v)| format!("{}:{}", steady(&format!("{k:?}")), said(v)))
                    .collect(),
                ['{', '}'],
            ),
            Value::Array(a) => sorted(a.iter().map(said).collect(), ['[', ']']),
            leaf => steady(&leaf.to_string()),
        }
    }
    let text = std::str::from_utf8(body).ok()?;
    let text = crate::left::trial_names(text, names);
    let one = |t: &str| serde_json::from_str(t).map(|v| said(&v));
    let whole = one(&text).unwrap_or_else(|_| {
        let lines = text.lines().map(|l| one(l).unwrap_or_else(|_| steady(l)));
        sorted(lines.collect(), ['(', ')'])
    });
    Some(hash_of(&whole))
}

fn hash_of(text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

/// A text with its ids and its times read as one word each.
fn steady(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    let mut spans = crate::profile::id_spans(text);
    // (an id of hex digits is all digits now and then: a quoted run of six
    // or more is taken as one, a number a program counts with is not quoted)
    let quoted = text.match_indices('"').map(|(i, _)| i + 1);
    spans.extend(quoted.filter_map(|i| {
        let n = text[i..].bytes().take_while(u8::is_ascii_digit).count();
        (n >= 6 && text[i + n..].starts_with('"')).then_some(i..i + n)
    }));
    // … and so is a folder's name of as many digits as an id has
    // (`db-43380037/wal/…`: of eight hex digits, one in forty-three)
    spans.extend(text.match_indices('/').filter_map(|(end, _)| {
        let n = (text[..end].bytes().rev())
            .take_while(u8::is_ascii_digit)
            .count();
        let start = end - n;
        let alone = !(text[..start].bytes().next_back()).is_some_and(|b| b.is_ascii_alphanumeric());
        (matches!(n, 8 | 12 | 16 | 32) && alone).then_some(start..end)
    }));
    spans.sort_by_key(|s| s.start);
    for span in spans {
        if span.start < from {
            continue;
        }
        out.push_str(&text[from..span.start]);
        out.push_str("{id}");
        from = span.end;
    }
    out.push_str(&text[from..]);
    out
}

/// Whether `again`, a program run a second time after `first` was ended
/// part-way, did what a clean run does and on its own: the requests of
/// `clean`, answered alike, and nothing read, looked at or listed that
/// `first` had left. All it left is then a clean run's, whatever its
/// contents (a random sample, a time) were this time.
pub fn on_its_own(clean: &[Record], first: &[Record], again: &[Record], names: &[&str]) -> bool {
    let shape = |rs: &[Record]| {
        let mut all: BTreeMap<(String, Option<u16>, String), usize> = BTreeMap::new();
        for r in rs {
            // (a read past what it needs, sent or not, is the same reading)
            let keys = r.header(reqlog::KEYS_HEADER).unwrap_or("");
            let asked = (reading_of(r, names), r.status, keys.to_string());
            *all.entry(asked).or_default() += 1;
        }
        all
    };
    if shape(clean) != shape(again) {
        return false;
    }
    let at = |r: &Record| {
        Some((
            r.bucket.as_deref()?.to_string(),
            r.key.as_deref()?.to_string(),
        ))
    };
    // (what these took is not in their key)
    if (first.iter()).any(|r| matches!(r.kind.as_str(), "DeleteObjects" | "RenameObject")) {
        return false;
    }
    // what the first left, until the second writes it
    let mut left: BTreeSet<(String, String)> = first
        .iter()
        .filter(|r| changes(r) && crate::left::made(r))
        .filter_map(at)
        .collect();
    let mut steps: Vec<(i64, bool, &Record)> = again
        .iter()
        .map(|r| match changes(r) {
            true => (crate::profile::end_us(r), true, r),
            false => (crate::profile::start_us(r), false, r),
        })
        .collect();
    steps.sort_by_key(|(t, write, r)| (*t, *write, r.id));
    for (_, write, r) in steps {
        if crate::stored::copy_source(r).is_some_and(|from| left.contains(&from)) {
            return false;
        }
        if write {
            // (its changes that rest on what is there are no write of its own)
            if sonde_proxy::fault::condition_of(r).is_some() || r.kind == "DeleteObjects" {
                return false;
            }
            if let Some(k) = at(r).filter(|_| crate::left::made(r)) {
                left.remove(&k);
            }
        } else if let Some(k) = at(r) {
            let reads = matches!(r.method.as_str(), "GET" | "HEAD");
            if reads && left.contains(&k) {
                return false;
            }
        } else if reqlog::is_listing(&r.kind) {
            let prefix = crate::episode::query(r, "prefix").unwrap_or("");
            let seen = |(b, k): &(String, String)| {
                r.bucket.as_deref() == Some(b.as_str()) && k.starts_with(prefix)
            };
            if left.iter().any(seen) {
                return false;
            }
        }
    }
    // (nothing of the first's still there: an object more, or an old one)
    left.is_empty()
}

/// `[data]` in `sonde.toml`: what the trials of the data take as right.
/// Each pattern is a key's, from any folder of it down (`state/*.json`
/// matches `etl-clean/state/a.json`): `*` within a folder, `**` across,
/// one ending in `/` all under it.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Rules {
    /// Not meant to be run again after a crash: `crash` is not tried.
    pub crash: Option<bool>,
    /// Never two at once: `two-copies` is not tried.
    pub two_copies: Option<bool>,
    /// Its requests are not refused for good: `denied` is not tried.
    pub denied: Option<bool>,
    /// Objects that are not its data (logs, reports of the run).
    #[serde(default)]
    pub ignore: Vec<String>,
    /// Where there may be more objects than one run leaves (a table's files,
    /// read by what its log names).
    #[serde(default)]
    pub may_repeat: Vec<String>,
    /// Where one more is an error (a folder read whole).
    #[serde(default)]
    pub exact: Vec<String>,
}

impl Rules {
    fn any(patterns: &[String], key: &str) -> bool {
        patterns.iter().any(|p| matches(p, key))
    }
}

/// Whether `pattern` is `key`'s, or that of its part from a folder down.
fn matches(pattern: &str, key: &str) -> bool {
    fn glob(p: &[u8], k: &[u8]) -> bool {
        match p {
            [] => k.is_empty(),
            [b'*', b'*', rest @ ..] => (0..=k.len()).any(|i| glob(rest, &k[i..])),
            [b'*', rest @ ..] => {
                let end = k.iter().position(|c| *c == b'/').unwrap_or(k.len());
                (0..=end).any(|i| glob(rest, &k[i..]))
            }
            [b'?', rest @ ..] => k.first().is_some_and(|c| *c != b'/') && glob(rest, &k[1..]),
            [c, rest @ ..] => k.first() == Some(c) && glob(rest, &k[1..]),
        }
    }
    let mut p = pattern.trim_start_matches('/').to_string();
    if p.ends_with('/') {
        p.push_str("**");
    }
    std::iter::once(0)
        .chain(key.match_indices('/').map(|(i, _)| i + 1))
        .any(|i| glob(p.as_bytes(), &key.as_bytes()[i..]))
}

/// A write a crash is tried after: how its key reads, and which of the
/// writes that read so it is.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Point {
    reading: String,
    nth: usize,
    /// Which of the run's writes it is, from 1.
    pub at: usize,
}

fn reading_of(r: &Record, names: &[&str]) -> String {
    format!(
        "{} {}/{}",
        r.kind,
        r.bucket.as_deref().unwrap_or(""),
        stable_key(r.key.as_deref().unwrap_or(""), names)
    )
}

/// The writes of a clean run a crash is tried after, `most` of them, and how
/// many it made. All when they are few. Else the first and the last, then
/// those the run shows to be a danger (46.2), then those a run turns on (a key written once of its kind, or written over, or
/// on a condition: a marker, a state, a log's commit), then the rest, each
/// spread over the run.
pub fn points(clean: &[Record], most: usize) -> (Vec<Point>, usize) {
    let mut made: Vec<&Record> = clean
        .iter()
        .filter(|r| changes(r) && crate::left::made(r))
        .collect();
    made.sort_by_key(|r| (crate::profile::end_us(r), r.id));
    let names = [crate::trial_plan::CLEAN];
    let mut count: HashMap<String, usize> = HashMap::new();
    let mut of_key: HashMap<(&str, &str), usize> = HashMap::new();
    let all: Vec<Point> = made
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let reading = reading_of(r, &names);
            let nth = count.entry(reading.clone()).or_default();
            *nth += 1;
            if let (Some(b), Some(k)) = (r.bucket.as_deref(), r.key.as_deref()) {
                *of_key.entry((b, k)).or_default() += 1;
            }
            Point {
                nth: *nth,
                reading,
                at: i + 1,
            }
        })
        .collect();
    let n = all.len();
    if n <= most {
        return (all, n);
    }
    let turns: Vec<usize> = (0..n)
        .filter(|i| {
            let r = made[*i];
            count[&all[*i].reading] == 1
                || sonde_proxy::fault::condition_of(r).is_some()
                || r.bucket
                    .as_deref()
                    .zip(r.key.as_deref())
                    .is_some_and(|k| of_key.get(&k).is_some_and(|n| *n > 1))
        })
        .collect();
    let mut chosen = BTreeSet::from([0, n - 1]);
    // where the run itself shows what a crash would leave: just after a
    // delete of what is not written yet, just after a marker of what is not
    // there yet; then wherever its deletes give way to writes
    let batches: Vec<(usize, Vec<reqlog::Deleted>)> = clean
        .iter()
        .enumerate()
        .filter(|(_, r)| r.kind == "DeleteObjects")
        .filter_map(|(i, r)| {
            Some((
                i,
                reqlog::deleted_objects(r.rare().request_body.as_deref()?),
            ))
        })
        .collect();
    let gaps = crate::publish::deleted_first(clean, &batches);
    let early = crate::publish::early(clean);
    let risky: Vec<u64> = (gaps.iter().filter_map(|g| g.deletes.last()))
        .chain(early.iter().map(|e| &e.marker))
        .map(|i| clean[*i].id)
        .collect();
    let deletes = |r: &Record| matches!(r.kind.as_str(), "DeleteObject" | "DeleteObjects");
    let risky: Vec<usize> = (0..n).filter(|i| risky.contains(&made[*i].id)).collect();
    let gives_way: Vec<usize> = (0..n - 1)
        .filter(|i| deletes(made[*i]) && !deletes(made[*i + 1]))
        .collect();
    let mut spread = |from: &[usize], upto: usize| {
        let left: Vec<usize> = from
            .iter()
            .copied()
            .filter(|i| !chosen.contains(i))
            .collect();
        let want = upto.saturating_sub(chosen.len()).min(left.len());
        for j in 0..want {
            chosen.insert(left[(2 * j + 1) * left.len() / (2 * want)]);
        }
    };
    spread(&risky, most.div_ceil(2));
    spread(&gives_way, most.div_ceil(2));
    // (the rest keep a place: a crash among the outputs is one too)
    spread(&turns, most - most / 4);
    spread(&(0..n).collect::<Vec<_>>(), most);
    let all: Vec<Point> = all
        .into_iter()
        .enumerate()
        .filter(|(i, _)| chosen.contains(i))
        .map(|(_, p)| p)
        .collect();
    (all, n)
}

/// Says of each write a run makes, as it is made, whether it is `point`'s:
/// what [`sonde_proxy::crash::Crash`] asks.
pub fn at_point(point: Point, name: String) -> impl Fn(&Record) -> bool + Send + Sync {
    let seen = std::sync::atomic::AtomicUsize::new(0);
    move |r| {
        if !changes(r) {
            return false;
        }
        let names = [name.as_str(), crate::trial_plan::CLEAN];
        // (the clean run's own reading of a word `clean` in a key is the
        // same: each reads both names)
        reading_of(r, &names) == point.reading
            && seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1 == point.nth
    }
}

/// `point`'s write among those a run named `name` made.
pub fn found(point: &Point, name: &str, records: &[Record]) -> Option<Where> {
    let mut made: Vec<&Record> = records.iter().filter(|r| crate::left::made(r)).collect();
    made.sort_by_key(|r| (crate::profile::end_us(r), r.id));
    let at = at_point(point.clone(), name.into());
    made.into_iter().find(|r| at(r)).map(where_of)
}

/// A request refused for good: how its kind and place read, and which of
/// those that read so it is.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Target {
    pub kind: String,
    reading: String,
    nth: usize,
}

/// What a program may be refused, and be told so: its listings, its reads,
/// its writes and its deletes. An upload in parts is refused as it begins, as
/// a store that lets no one write there does.
const DENIABLE: &[&str] = &[
    "GetObject",
    "HeadObject",
    "ListObjects",
    "ListObjectsV2",
    "PutObject",
    "CopyObject",
    "CreateMultipartUpload",
    "DeleteObject",
    "DeleteObjects",
];

fn place_reading(kind: &str, bucket: Option<&str>, at: &str, names: &[&str]) -> String {
    format!("{kind} {}/{}", bucket.unwrap_or(""), stable_key(at, names))
}

/// The requests of a clean run to refuse, one of each kind and place, `most`
/// of them, in the order they came; and how many kinds there are. Each is
/// the middle one of its kind, which has others before and after it. First
/// the reads of what the program also writes (a state, a ledger: refused,
/// some take it for empty and begin it anew), then its writes and batches of
/// deletes, then what else it reads, then its listings.
pub fn targets(clean: &[Record], most: usize) -> (Vec<Target>, usize) {
    let names = [crate::trial_plan::CLEAN];
    let mut sent: Vec<&Record> = clean
        .iter()
        .filter(|r| DENIABLE.contains(&r.kind.as_str()))
        .collect();
    sent.sort_by_key(|r| (r.time, r.id));
    let wrote: HashSet<(Option<&str>, Option<&str>)> = clean
        .iter()
        .filter(|r| changes(r) && r.key.is_some())
        .map(|r| (r.bucket.as_deref(), r.key.as_deref()))
        .collect();
    struct Of<'a> {
        n: usize,
        /// Those the store did: which of its kind each was.
        done: Vec<(usize, &'a Record)>,
    }
    let mut kinds: BTreeMap<String, Of> = BTreeMap::new();
    for r in sent {
        let at = match r.key.as_deref() {
            Some(k) => k,
            None => crate::episode::query(r, "prefix").unwrap_or(""),
        };
        let reading = place_reading(&r.kind, r.bucket.as_deref(), at, &names);
        let of = kinds.entry(reading).or_insert(Of {
            n: 0,
            done: Vec::new(),
        });
        of.n += 1;
        if crate::left::made(r) {
            of.done.push((of.n, r));
        }
    }
    let mut all: Vec<(u8, chrono::DateTime<chrono::Utc>, Target)> = kinds
        .into_iter()
        .filter_map(|(reading, of)| {
            let (nth, r) = *of.done.get(of.done.len() / 2)?;
            let rank = match r.kind.as_str() {
                "GetObject" if wrote.contains(&(r.bucket.as_deref(), r.key.as_deref())) => 0,
                "PutObject" | "CopyObject" | "CreateMultipartUpload" | "DeleteObjects" => 1,
                "GetObject" => 2,
                _ => 3,
            };
            let kind = r.kind.to_string();
            Some((rank, r.time, Target { kind, reading, nth }))
        })
        .collect();
    let n = all.len();
    all.sort_by_key(|(rank, at, _)| (*rank, *at));
    all.truncate(most);
    all.sort_by_key(|(_, at, _)| *at);
    (all.into_iter().map(|(.., t)| t).collect(), n)
}

/// Says of each request a run sends, as it comes, whether it is `target`:
/// what [`sonde_proxy::fault::Aim`] asks.
pub fn is_target(
    target: Target,
    name: String,
) -> impl Fn(&sonde_proxy::fault::Asked<'_>) -> bool + Send + Sync {
    let seen = std::sync::atomic::AtomicUsize::new(0);
    move |a| {
        if a.op != target.kind {
            return false;
        }
        let prefix = a.query.iter().find(|(k, _)| k == "prefix");
        let at = a.key.or(prefix.map(|(_, v)| v.as_str())).unwrap_or("");
        let names = [name.as_str(), crate::trial_plan::CLEAN];
        place_reading(a.op, a.bucket, at, &names) == target.reading
            && seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1 == target.nth
    }
}

/// A folder a run makes anew under a name of its own is listed by no other:
/// what one run left there, no other run finds.
fn own_folder(prefix: &str, runs: &[State], names: &[&str]) -> bool {
    let place = |k: &str| crate::left::trial_names(k, names);
    let here = place(prefix);
    // (an id of hex digits is all digits now and then: 49.0, its folder was
    // every run's)
    let digits = |w: &str| w.len() >= 8 && w.bytes().all(|b| b.is_ascii_digit());
    let named = !crate::profile::id_spans(prefix).is_empty()
        || prefix.split(['/', '-', '_', '.']).any(digits);
    named && !(runs.iter().flat_map(|s| &s.objects)).any(|o| place(&o.key).starts_with(&here))
}

/// The kinds of object (bucket and [`stable_key`]) a clean run reads whole:
/// after a listing, more than half of those that were there are read before
/// it is listed again. Judged at the listing that had the most of the kind,
/// so that one that reads the newest alone is told from one that reads all.
/// More of a kind read whole is more data to the program itself; more of any
/// other is not. `own`: a prefix no other run lists.
pub fn read_whole(
    clean: &[Record],
    names: &[&str],
    own: impl Fn(&str) -> bool,
) -> BTreeSet<(String, String)> {
    struct Listing<'a> {
        at: i64,
        bucket: &'a str,
        prefix: &'a str,
        after: &'a str,
        /// When the same place is listed anew.
        until: i64,
    }
    // (the pages of one listing are one: those that go on from a token)
    let mut listings: Vec<Listing> = clean
        .iter()
        .filter(|r| reqlog::is_listing(&r.kind) && crate::left::made(r))
        .filter(|r| crate::episode::query(r, "continuation-token").is_none())
        .filter(|r| !own(crate::episode::query(r, "prefix").unwrap_or("")))
        .filter_map(|r| {
            Some(Listing {
                at: crate::profile::start_us(r),
                bucket: r.bucket.as_deref()?,
                prefix: crate::episode::query(r, "prefix").unwrap_or(""),
                after: (crate::episode::query(r, "start-after"))
                    .or_else(|| crate::episode::query(r, "marker"))
                    .unwrap_or(""),
                until: i64::MAX,
            })
        })
        .collect();
    listings.sort_by_key(|l| l.at);
    let mut next: HashMap<(&str, &str), i64> = HashMap::new();
    for l in listings.iter_mut().rev() {
        if let Some(t) = next.insert((l.bucket, l.prefix), l.at) {
            l.until = t;
        }
    }
    // each object: when it was first there, and the reads of it
    type Seen<'a> = (i64, Vec<i64>);
    let mut kinds: BTreeMap<(String, String), BTreeMap<&str, Seen>> = BTreeMap::new();
    for r in clean.iter().filter(|r| crate::left::made(r)) {
        let (Some(b), Some(k)) = (r.bucket.as_deref(), r.key.as_deref()) else {
            continue;
        };
        let read = r.kind == "GetObject";
        if !read && (!changes(r) || r.kind.starts_with("Delete")) {
            continue;
        }
        let kind = (b.to_string(), stable_key(k, names));
        let seen = (kinds.entry(kind).or_default().entry(k)).or_insert((i64::MAX, Vec::new()));
        if read {
            // (read and never written by this run: there before it)
            seen.1.push(crate::profile::start_us(r));
        } else {
            seen.0 = seen.0.min(crate::profile::end_us(r));
        }
    }
    kinds
        .into_iter()
        .filter(|((bucket, _), objects)| {
            let most = listings
                .iter()
                .filter(|l| l.bucket == bucket)
                .filter_map(|l| {
                    let there = objects.iter().filter(|(k, (made, _))| {
                        k.starts_with(l.prefix)
                            && **k > l.after
                            && (*made == i64::MAX || *made <= l.at)
                    });
                    let (mut n, mut read) = (0, 0);
                    for (_, (_, reads)) in there {
                        n += 1;
                        read += usize::from(reads.iter().any(|t| (l.at..l.until).contains(t)));
                    }
                    (n > 0).then_some((n, read))
                })
                .max();
            most.is_some_and(|(n, read)| 2 * read > n)
        })
        .map(|(k, _)| k)
        .collect()
}

/// What a run wrote after its refused delete, elsewhere, under the name of
/// a folder the delete left standing (`receipts/p-1041.json` of
/// `people/p-1041/…`).
pub fn claimed(records: &[Record]) -> Option<String> {
    let refused = refused(records).filter(|r| r.kind.starts_with("DeleteObject"))?;
    let failed = refused.not_deleted();
    let keys: Vec<&str> = match refused.key.as_deref() {
        Some(k) => vec![k],
        None => failed.keys.clone(),
    };
    let after = crate::profile::end_us(refused);
    // (a run's own name, and a word short enough to be any folder's, name no
    // one thing: at least three letters, one of them a digit)
    let folders: BTreeSet<&str> = keys
        .iter()
        .filter_map(|k| k.rsplit_once('/'))
        .flat_map(|(folder, _)| folder.split('/'))
        .filter(|w| w.len() >= 3 && w.bytes().any(|b| b.is_ascii_digit()))
        .collect();
    records
        .iter()
        .filter(|r| r.kind == "PutObject" && crate::left::made(r))
        .filter(|r| crate::profile::start_us(r) >= after)
        .filter_map(|r| r.key.as_deref())
        .find(|k| {
            let name = k.rsplit('/').next().unwrap_or(k);
            let stem = name.split_once('.').map_or(name, |(s, _)| s);
            folders.contains(stem)
        })
        .map(str::to_string)
}

/// Whether the program went on to a marker (`_SUCCESS`, `manifest.json`)
/// after it was refused a request: whoever goes by that takes the rest for
/// whole, whatever the program printed.
pub fn marked(records: &[Record]) -> bool {
    let Some(after) = refused(records).map(crate::profile::end_us) else {
        return false;
    };
    (records.iter()).any(|r| {
        crate::publish::writes_object(r)
            && crate::profile::start_us(r) >= after
            && r.key.as_deref().is_some_and(crate::publish::is_marker)
    })
}

/// The request a run was refused, among its records.
pub fn refused(records: &[Record]) -> Option<&Record> {
    records
        .iter()
        .filter(|r| crate::trial::faulted(r))
        .min_by_key(|r| (r.time, r.id))
}

/// How a kind of object is told right.
#[derive(Debug, Clone, PartialEq)]
enum By {
    Etag(Vec<String>),
    Text(Vec<u64>),
    /// The same whatever the order it was put together in.
    Unordered(Vec<u64>),
    /// Two clean runs wrote it otherwise: only that it is there, and about as
    /// large.
    Count,
}

#[derive(Debug, Clone)]
struct Kind {
    /// How many two clean runs leave: the fewer, the more.
    least: usize,
    most: usize,
    by: By,
    /// The least and the most bytes of one, where each run's say.
    sizes: Option<(u64, u64)>,
}

/// Whether an object's size is one no clean run's are near: less than half
/// of the smallest, or more than one and a half times the largest (rows
/// lost, rows twice).
fn odd_size(size: Option<u64>, sizes: Option<(u64, u64)>) -> bool {
    let (Some(n), Some((least, most))) = (size, sizes) else {
        return false;
    };
    n * 2 < least || n * 2 > most * 3
}

/// What a clean run leaves, as far as two of them agree.
#[derive(Debug, Clone)]
pub struct Baseline {
    kinds: BTreeMap<(String, String), Kind>,
    /// Of kinds no two clean runs name alike, and that only chance tells
    /// apart ([`crate::profile::alike_by_chance`]): one, that all are read as.
    chance: Vec<(String, String)>,
    /// Tables the runs commit to, and how many versions each has after one.
    tables: BTreeMap<(String, String), usize>,
    names: Vec<String>,
    rules: Rules,
    pub unknown: bool,
    /// Kinds the clean run reads whole ([`read_whole`]).
    whole: BTreeSet<(String, String)>,
}

type Kinds<'a> = BTreeMap<(String, String), Vec<&'a Object>>;

impl Baseline {
    /// Of `runs`, each from the same start with nothing done to it. `names`:
    /// every place the trial's runs have, so that a word of the program's own
    /// that is one of them reads alike in all.
    pub fn of(runs: &[State], names: Vec<String>, rules: Rules) -> Baseline {
        let mut out = Baseline {
            kinds: BTreeMap::new(),
            chance: Vec::new(),
            tables: BTreeMap::new(),
            names,
            rules,
            unknown: runs.iter().any(|s| s.unknown),
            whole: BTreeSet::new(),
        };
        let mut read: Vec<Kinds> = runs.iter().map(|s| out.read(s)).collect();
        let everywhere = |k: &(String, String)| read.iter().all(|r| r.contains_key(k));
        let ofs: BTreeSet<&(String, String)> = (read.iter().flat_map(|r| r.keys()))
            .filter(|k| !everywhere(k))
            .collect();
        let mut chance: Vec<(String, String)> = Vec::new();
        for k in &ofs {
            if by_chance_of(&chance, k).is_none()
                && ofs.iter().any(|o| o != k && same_by_chance(o, k))
            {
                chance.push((*k).clone());
            }
        }
        let as_one = |k: (String, String)| match everywhere(&k) {
            true => k,
            false => by_chance_of(&chance, &k).cloned().unwrap_or(k),
        };
        let mut merged: Vec<Kinds> = Vec::new();
        for r in &read {
            let mut to: Kinds = BTreeMap::new();
            for (k, objects) in r {
                to.entry(as_one(k.clone())).or_default().extend(objects);
            }
            merged.push(to);
        }
        read = merged;
        out.chance = chance;
        let none = Vec::new();
        let mut kinds = BTreeMap::new();
        for k in read.iter().flat_map(|r| r.keys()) {
            if kinds.contains_key(k) {
                continue;
            }
            let each: Vec<&Vec<&Object>> = read.iter().map(|r| r.get(k).unwrap_or(&none)).collect();
            let tags = alike(&each, |o| o.etag.clone());
            let texts = alike(&each, |o| o.text);
            let unordered = alike(&each, |o| o.unordered);
            let bytes: Option<Vec<u64>> =
                each.iter().flat_map(|v| v.iter()).map(|o| o.size).collect();
            let sizes = each.iter().map(|v| v.len());
            kinds.insert(
                k.clone(),
                Kind {
                    least: sizes.clone().min().unwrap_or(0),
                    most: sizes.max().unwrap_or(0),
                    by: match (tags, texts) {
                        (Some(t), _) => By::Etag(t),
                        (_, Some(t)) => By::Text(t),
                        _ => unordered.map_or(By::Count, By::Unordered),
                    },
                    sizes: bytes.and_then(|b| Some((*b.iter().min()?, *b.iter().max()?))),
                },
            );
        }
        out.kinds = kinds;
        for s in runs {
            for (t, versions) in out.versions(s) {
                let most = out.tables.entry(t).or_default();
                *most = versions.len().max(*most);
            }
        }
        out
    }

    /// The tables `s` has commits of, and the versions of each.
    fn versions<'a>(&self, s: &'a State) -> BTreeMap<(String, String), BTreeSet<&'a str>> {
        let names: Vec<&str> = self.names.iter().map(String::as_str).collect();
        let mut out: BTreeMap<_, BTreeSet<&str>> = BTreeMap::new();
        for o in &s.objects {
            if let Some((root, version)) = commit_of(&o.key) {
                out.entry((o.bucket.clone(), stable_key(root, &names)))
                    .or_default()
                    .insert(version);
            }
        }
        out
    }

    /// The objects of `s` whose text is what tells them right, still to be read.
    pub fn to_read(&self, s: &State) -> Vec<usize> {
        let names: Vec<&str> = self.names.iter().map(String::as_str).collect();
        (0..s.objects.len())
            .filter(|i| {
                let o = &s.objects[*i];
                let k = self.kind_of((o.bucket.clone(), stable_key(&o.key, &names)));
                self.kinds
                    .get(&k)
                    .is_some_and(|k| matches!(k.by, By::Text(_) | By::Unordered(_)))
            })
            .collect()
    }

    fn read<'a>(&self, s: &'a State) -> Kinds<'a> {
        let names: Vec<&str> = self.names.iter().map(String::as_str).collect();
        let mut out: Kinds = BTreeMap::new();
        for o in &s.objects {
            if Rules::any(&self.rules.ignore, &o.key) {
                continue;
            }
            let reading = stable_key(&o.key, &names);
            let k = self.kind_of((o.bucket.clone(), reading));
            out.entry(k).or_default().push(o);
        }
        out
    }

    /// The kind an object of this reading is of: its own, or the one of
    /// names given by chance that it is one more of.
    fn kind_of(&self, k: (String, String)) -> (String, String) {
        match self.kinds.contains_key(&k) {
            true => k,
            false => by_chance_of(&self.chance, &k).cloned().unwrap_or(k),
        }
    }

    /// Objects whose content is not held against a trial's.
    pub fn varying(&self) -> usize {
        self.kinds
            .values()
            .filter(|k| k.by == By::Count)
            .map(|k| k.most)
            .sum()
    }

    /// Of those not compared, the ones nothing else tells of: a table's
    /// files are told by its commits, which are counted.
    pub fn untold(&self) -> usize {
        let of_table = |k: &(String, String)| {
            self.tables
                .keys()
                .any(|(b, root)| *b == k.0 && k.1.starts_with(root.as_str()))
        };
        self.kinds
            .iter()
            .filter(|(k, v)| v.by == By::Count && !of_table(k))
            .map(|(_, v)| v.most)
            .sum()
    }

    /// With what its clean run read ([`read_whole`]), to tell data from
    /// leftovers.
    pub fn reading(mut self, runs: &[State], clean: &[Record]) -> Baseline {
        let names: Vec<&str> = self.names.iter().map(String::as_str).collect();
        let own = |prefix: &str| own_folder(prefix, runs, &names);
        self.whole = read_whole(clean, &names, own);
        self
    }

    pub fn objects(&self) -> usize {
        self.kinds.values().map(|k| k.most).sum()
    }

    /// How what `got` left differs: none when it is what a clean run leaves.
    pub fn against(&self, got: &State) -> Option<Wrong> {
        let mut w = Wrong::default();
        let theirs = self.read(got);
        let none = Vec::new();
        // a table's files are what its commits name: more of them that no
        // commit does are nobody's rows (a killed writer's, a VACUUM's to
        // take), and what counts is a version more
        let tables = self.versions(got);
        let of_table = |k: &(String, String)| {
            self.tables
                .keys()
                .chain(tables.keys())
                .any(|(b, root)| *b == k.0 && k.1.starts_with(root.as_str()))
        };
        let mut commits: BTreeMap<&(String, String), usize> = tables
            .iter()
            .map(|(t, v)| {
                let clean = self.tables.get(t).copied().unwrap_or(0);
                (t, v.len().saturating_sub(clean))
            })
            .collect();
        // (the worst first: lost, then changed, then more)
        let mut worst: Option<(u8, String, Option<Where>)> = None;
        let mut note = |rank: u8, k: &(String, String), by: Option<Where>| {
            if worst.as_ref().is_none_or(|(r, ..)| rank < *r) {
                worst = Some((rank, format!("{}/{}", k.0, k.1), by));
            }
        };
        for k in self
            .kinds
            .keys()
            .chain(theirs.keys())
            .collect::<BTreeSet<_>>()
        {
            let there = theirs.get(k).unwrap_or(&none);
            let blank = Kind {
                least: 0,
                most: 0,
                by: By::Count,
                sizes: None,
            };
            let kind = self.kinds.get(k).unwrap_or(&blank);
            let n = there.len();
            let missing = kind.least.saturating_sub(n);
            let more = n.saturating_sub(kind.most);
            if missing > 0 {
                w.missing += missing;
                note(0, k, None);
            }
            // of those there, whose content none of a clean run's is
            let strange: Vec<&&Object> = match &kind.by {
                By::Etag(want) => unlike(there, want, |o| o.etag.clone()),
                By::Text(want) => unlike(there, want, |o| o.text),
                By::Unordered(want) => unlike(there, want, |o| o.unordered),
                By::Count => (there.iter())
                    .filter(|o| odd_size(o.size, kind.sizes))
                    .collect(),
            };
            let different = strange.len().saturating_sub(more);
            if different > 0 {
                w.different += different;
                note(1, k, strange.first().map(|o| o.by.clone()));
            }
            let exact = there.iter().any(|o| Rules::any(&self.rules.exact, &o.key));
            let mut extra = more;
            if more > 0 && !exact && of_table(k) {
                extra = there
                    .iter()
                    .find_map(|o| commit_of(&o.key))
                    .and_then(|(root, _)| {
                        let names: Vec<&str> = self.names.iter().map(String::as_str).collect();
                        commits.get_mut(&(k.0.clone(), stable_key(root, &names)))
                    })
                    .map_or(0, std::mem::take);
                if !Rules::any(&self.rules.may_repeat, &k.1) {
                    w.commits += extra;
                }
            }
            if extra > 0 && !Rules::any(&self.rules.may_repeat, &k.1) {
                w.extra += extra;
                w.exact |= exact;
                w.read |= self.whole.contains(k);
                note(2, k, there.last().map(|o| o.by.clone()));
            }
        }
        (w.missing + w.different + w.extra > 0).then(|| {
            if let Some((_, key, by)) = worst {
                w.key = Some(key);
                w.by = by;
            }
            w
        })
    }
}

/// Whether two kinds are of one bucket, and of names only chance tells apart.
fn same_by_chance(a: &(String, String), b: &(String, String)) -> bool {
    a.0 == b.0 && crate::profile::alike_by_chance(&a.1, &b.1)
}

fn by_chance_of<'a>(
    of: &'a [(String, String)],
    k: &(String, String),
) -> Option<&'a (String, String)> {
    of.iter().find(|c| same_by_chance(c, k))
}

/// A key without its run's name and what changes from run to run
/// ([`crate::profile::stable_name`]).
fn stable_key(key: &str, names: &[&str]) -> String {
    crate::profile::stable_name(&crate::left::trial_names(key, names))
}

/// The table a key is a commit of (its root, with the last slash) and the
/// version it commits: Delta's log, Iceberg's metadata, Lance's versions.
fn commit_of(key: &str) -> Option<(&str, &str)> {
    let (folder, name) = key.rsplit_once('/')?;
    let (above, log) = folder.rsplit_once('/').unwrap_or(("", folder));
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let version = match log {
        "_delta_log" => name.strip_suffix(".json"),
        "_versions" => name.strip_suffix(".manifest"),
        // (`00001-<uuid>` in a catalog's table, `v1` in a folder's: two of
        // one number are two tries at it, and the catalog has one)
        "metadata" => name.strip_suffix(".metadata.json").map(|v| {
            let v = v.strip_prefix('v').unwrap_or(v);
            v.split_once('-').map_or(v, |(n, _)| n)
        }),
        _ => None,
    }
    .filter(|v| digits(v))?;
    let root = if above.is_empty() { 0 } else { above.len() + 1 };
    Some((&key[..root], version))
}

/// What every run's objects of a kind have, when they all have the same.
fn alike<T: Ord>(runs: &[&Vec<&Object>], of: impl Fn(&Object) -> Option<T>) -> Option<Vec<T>> {
    let mut each = runs.iter().map(|v| sorted(v.iter().map(|o| of(o))));
    let first = each.next()??;
    each.all(|v| v.as_ref() == Some(&first)).then_some(first)
}

fn sorted<T: Ord>(v: impl Iterator<Item = Option<T>>) -> Option<Vec<T>> {
    let mut v = v.collect::<Option<Vec<T>>>()?;
    v.sort_unstable();
    Some(v)
}

/// The objects of `there` whose content is none left of `want`'s; one whose
/// content is not known is not one.
fn unlike<'a, T: PartialEq + Clone>(
    there: &'a [&'a Object],
    want: &[T],
    of: impl Fn(&Object) -> Option<T>,
) -> Vec<&'a &'a Object> {
    let mut left: Vec<T> = want.to_vec();
    there
        .iter()
        .filter(|o| {
            of(o).is_some_and(|c| match left.iter().position(|w| *w == c) {
                Some(i) => {
                    left.swap_remove(i);
                    false
                }
                None => true,
            })
        })
        .collect()
}

/// What a try left that a clean run does not.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Wrong {
    /// The write the program was ended after (a crash's try).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<Where>,
    /// Which of its writes that is, from 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub write: Option<usize>,
    /// Objects a clean run leaves that are not there.
    #[serde(default)]
    pub missing: usize,
    /// Objects there with other contents than two clean runs agree on.
    #[serde(default)]
    pub different: usize,
    /// Objects more than a clean run leaves.
    #[serde(default)]
    pub extra: usize,
    /// One of them, the worst first (missing, then different, then extra),
    /// its key read without what changes from run to run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// The write that left it, when it is there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<Where>,
    /// The kind of request it was refused (`denied`'s try).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused: Option<String>,
    /// What the program run again exited, when not 0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit: Option<i32>,
    /// It had not ended after ten times the clean run's time, and sonde
    /// ended it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub endless: bool,
    /// Extra ones are where `[data] exact` says none may be.
    #[serde(skip)]
    pub exact: bool,
    /// The extra ones are of a kind its clean run reads whole ([`read_whole`]):
    /// they are data to it, not leftovers.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub read: bool,
    /// `denied`: what it wrote afterwards under the name of what the refused
    /// delete left there (a receipt, a mark): it took it for deleted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claimed: Option<String>,
    /// `denied`: its output said what failed (50.0).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub told: bool,
    /// How many of the extra ones are a table's commits.
    #[serde(skip)]
    pub commits: usize,
}

/// A trial of the data, in figures.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Data {
    /// Writes a crash was tried after (two copies: how many
    /// interleavings), of `writes`.
    pub tried: usize,
    pub writes: usize,
    /// Objects a clean run leaves, and of them those whose content two
    /// clean runs do not agree on: counted, not compared.
    pub objects: usize,
    #[serde(default)]
    pub varying: usize,
    /// Of `varying`, those nothing else tells of (a table's files are told
    /// by its commits): with any, "survived" is not known (44.0).
    #[serde(default)]
    pub untold: usize,
    /// `denied`: of `tried`, those the program stopped at with an error, as
    /// it should.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped: Option<usize>,
    /// `denied`: of `wrong`, those whose output said what failed (50.0).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub told: usize,
    /// The tries that left other data, or did not end well.
    #[serde(default)]
    pub wrong: Vec<Wrong>,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

/// What a run's output says of a failure: its lines that speak of one, each
/// as the hash of its words, so that two runs' are held together and none
/// of what a program printed is kept.
#[derive(Debug, Default)]
pub struct Telling {
    line: Vec<u8>,
    said: BTreeSet<u64>,
}

impl Telling {
    /// The longest line it reads whole, and the most it keeps.
    const LINE: usize = 4096;
    const LINES: usize = 1000;

    pub fn hears(&mut self, bytes: &[u8]) {
        for b in bytes {
            if matches!(b, b'\n' | b'\r') {
                self.ends_line();
            } else if self.line.len() < Self::LINE {
                self.line.push(*b);
            }
        }
    }

    fn ends_line(&mut self) {
        let line = std::mem::take(&mut self.line);
        let line = String::from_utf8_lossy(&line).to_lowercase();
        const OF: &[&str] = &[
            "error",
            "exception",
            "traceback",
            "panic",
            "fail",
            "denied",
            "forbidden",
            "403",
            "refused",
            "unable",
            "cannot",
            "can't",
            "could not",
            "couldn't",
            "not stored",
            "not saved",
            "skipp",
        ];
        if self.said.len() < Self::LINES && OF.iter().any(|w| line.contains(w)) {
            // (its numbers and ids aside: another run's are others)
            use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};
            let words: Vec<&str> = (line.split(|c: char| !c.is_alphanumeric()))
                .filter(|w| !w.is_empty() && !w.contains(|c: char| c.is_ascii_digit()))
                .collect();
            self.said
                .insert(BuildHasherDefault::<DefaultHasher>::default().hash_one(words));
        }
    }

    /// The run ended: what it said.
    pub fn ends(mut self) -> BTreeSet<u64> {
        self.ends_line();
        self.said
    }
}

/// Whether all a try left more than a clean run does are a table's commits.
fn commits_alone(w: &Wrong) -> bool {
    rank(w) == 2 && w.commits == w.extra && w.exit.is_none() && !w.endless
}

/// How bad: data missing, then changed, then more of it, then an end alone.
pub fn rank(w: &Wrong) -> u8 {
    match w {
        w if w.missing > 0 => 0,
        w if w.different > 0 => 1,
        w if w.extra > 0 => 2,
        _ => 3,
    }
}

/// The verdict of a trial of the data: broke when data is lost or changed,
/// or a run after a crash fails with its data short; degraded when there is
/// more of it, or the data is whole and the program run again fails;
/// unclear when all there is more of is a table's commits (right for a
/// program that overwrites, its rows twice for one that appends), or when
/// contents that could not be compared are all that is left to doubt.
pub fn verdict(
    scenario: &sonde_proxy::fault::Scenario,
    data: Data,
    requests: (usize, usize),
) -> Trial {
    let crash = scenario.name == sonde_proxy::fault::CRASH;
    let denied = scenario.name == sonde_proxy::fault::DENIED;
    let worst = (data.wrong.iter()).min_by_key(|w| (w.told, rank(w), w.claimed.is_none()));
    let standing = match worst {
        None if data.tried == 0 => Standing::Untested,
        None if data.untold > 0 => Standing::Unclear,
        None => Standing::Survived,
        Some(_) if denied && data.told == data.wrong.len() => Standing::Told,
        Some(_)
            if data
                .wrong
                .iter()
                .filter(|w| !w.told)
                .any(|w| rank(w) < 2 || w.claimed.is_some() || (w.extra > 0 && w.exact)) =>
        {
            Standing::Broke
        }
        Some(_) if data.wrong.iter().all(commits_alone) => Standing::Unclear,
        Some(_) if data.wrong.iter().all(leftovers) => Standing::Leftovers,
        Some(_) => Standing::Degraded,
    };
    let s = |n: usize| if n == 1 { "" } else { "s" }.to_string();
    let none = Wrong::default();
    let finding = worst
        .or_else(|| (standing == Standing::Unclear).then_some(&none))
        .map(|w| {
            if w == &none {
                return TrialFinding {
                    why: vec![vec![Said::new(
                        "trial.why.data.untold",
                        &[("n", data.untold.to_string()), ("s", s(data.untold))],
                    )]],
                    at: None,
                    sdk: None,
                    advice: Some(Said::new("trial.advice.data.untold", &[])),
                    callers: Vec::new(),
                };
            }
            let mut why = vec![if denied {
                Said::new(
                    "trial.why.data.denied",
                    &[
                        ("op", w.refused.clone().unwrap_or_default()),
                        ("wrong", (data.wrong.len() - data.told).to_string()),
                        ("tried", data.tried.to_string()),
                    ],
                )
            } else if crash {
                Said::new(
                    "trial.why.data.crash",
                    &[
                        ("wrong", data.wrong.len().to_string()),
                        ("tried", data.tried.to_string()),
                    ],
                )
            } else {
                Said::new("trial.why.data.copies", &[])
            }];
            let key = w.key.clone().unwrap_or_default();
            for (n, which) in [
                (w.missing, "trial.why.data.missing"),
                (w.different, "trial.why.data.different"),
                (w.extra, "trial.why.data.extra"),
            ] {
                if n > 0 {
                    if why.len() > 1 {
                        why.push(Said::new("trial.why.data.and", &[]));
                    }
                    why.push(Said::new(which, &[("n", n.to_string()), ("s", s(n))]));
                }
            }
            if !key.is_empty() {
                why.push(Said::new("trial.why.data.key", &[("key", key)]));
            }
            if let Some(claimed) = &w.claimed {
                why.push(Said::new(
                    "trial.why.data.claimed",
                    &[("key", claimed.clone())],
                ));
            }
            let end = match w.exit {
                _ if w.endless && denied => Some(Said::new("trial.why.data.denied.endless", &[])),
                _ if w.endless => Some(Said::new("trial.why.data.endless", &[])),
                Some(x) => Some(Said::new("trial.why.data.exit", &[("exit", x.to_string())])),
                None => None,
            };
            if let Some(end) = end {
                if why.len() > 1 {
                    why.push(Said::new("trial.why.data.and", &[]));
                }
                why.push(end);
            }
            let advice = match (crash, rank(w)) {
                _ if denied => match w.refused.as_deref() {
                    Some("DeleteObjects") => "trial.advice.denied.deletes",
                    Some("GetObject" | "HeadObject" | "ListObjects" | "ListObjectsV2") => {
                        "trial.advice.denied.read"
                    }
                    _ => "trial.advice.denied.write",
                },
                _ if standing == Standing::Leftovers => "trial.advice.data.leftovers",
                (_, 2) if w.commits > 0 => "trial.advice.data.commits",
                (false, 0..=2) => "trial.advice.data.copies",
                (_, 0) => "trial.advice.data.missing",
                (_, 1) => "trial.advice.data.different",
                (_, 2) => "trial.advice.data.extra",
                _ => "trial.advice.data.exit",
            };
            // the line to change is the write that left the wrong object, else
            // the one the program was ended after
            // (of a refusal, the one refused: what took its error for nothing)
            let at = match denied {
                true => w.after.clone(),
                false => w.by.clone().or_else(|| w.after.clone()),
            };
            let mut callers: Vec<(String, usize)> = Vec::new();
            for w in at
                .iter()
                .chain(data.wrong.iter().filter_map(|w| match denied {
                    true => w.after.as_ref(),
                    false => w.by.as_ref(),
                }))
            {
                if let Some(c) = &w.caller {
                    match callers.iter_mut().find(|(x, _)| x == c) {
                        Some((_, n)) => *n += 1,
                        None => callers.push((c.clone(), 0)),
                    }
                }
            }
            for c in &mut callers {
                c.1 = c.1.max(1);
            }
            TrialFinding {
                why: vec![why],
                at,
                // (what to change is the program's order of writes, no SDK's setting)
                sdk: None,
                advice: Some(Said::new(advice, &[])),
                callers,
            }
        });
    Trial {
        standing,
        // (the last run of the try the verdict turns on)
        exit: worst.and_then(|w| w.exit).unwrap_or(0),
        requests: requests.0,
        clean_requests: requests.1,
        finding,
        data: Some(data),
        ..Trial::none(scenario)
    }
}

/// Whether a try left nothing amiss but objects more, of a kind nothing of
/// the program's reads whole.
fn leftovers(w: &Wrong) -> bool {
    rank(w) == 2
        && w.commits == 0
        && !w.read
        && w.claimed.is_none()
        && w.exit.is_none()
        && !w.endless
}

/// ` · objects more than its clean run leaves after 3 (b/x/{uuid}.json, up to 16): …`.
fn leftovers_line(d: &Data) -> String {
    let most = d.wrong.iter().max_by_key(|w| w.extra);
    p(
        "trial.data.leftovers",
        &[
            ("n", d.wrong.len().to_string()),
            ("key", most.and_then(|w| w.key.clone()).unwrap_or_default()),
            ("most", most.map_or(0, |w| w.extra).to_string()),
        ],
    )
    .en()
}

/// The figures of a trial of the data, in its line.
pub fn line(t: &Trial, d: &Data) -> String {
    let crash = t.scenario == sonde_proxy::fault::CRASH;
    if let Some(stopped) = d.stopped {
        let n = |n: usize| [("n", n.to_string())];
        let mut out = p("trial.data.denied", &[("tried", d.tried.to_string())]).en();
        if stopped > 0 {
            out.push_str(&p("trial.data.denied.stopped", &n(stopped)).en());
        }
        let right = d.tried - stopped.min(d.tried) - d.wrong.len().min(d.tried - stopped);
        if right > 0 && t.standing != Standing::Unclear {
            out.push_str(&p("trial.data.denied.right", &n(right)).en());
        }
        if t.standing == Standing::Leftovers {
            out.push_str(&leftovers_line(d));
        } else {
            if d.told > 0 {
                out.push_str(&p("trial.data.denied.told", &n(d.told)).en());
            }
            if d.wrong.len() > d.told {
                out.push_str(&p("trial.data.denied.wrong", &n(d.wrong.len() - d.told)).en());
            }
        }
        if t.standing == Standing::Unclear {
            for said in t.reasons() {
                out.push_str(" · ");
                out.push_str(&said);
            }
        }
        return out;
    }
    let mut out = if crash {
        p(
            if d.tried == d.writes {
                "trial.data.crash.all"
            } else {
                "trial.data.crash"
            },
            &[
                ("tried", d.tried.to_string()),
                ("writes", d.writes.to_string()),
            ],
        )
        .en()
    } else {
        p("trial.data.copies", &[]).en()
    };
    if d.wrong.is_empty() && d.tried > 0 && t.standing != Standing::Unclear {
        out.push_str(&p("trial.data.same", &[("n", d.objects.to_string())]).en());
    }
    if t.standing == Standing::Leftovers {
        out.push_str(&leftovers_line(d));
    } else if crash && !d.wrong.is_empty() {
        out.push_str(&p("trial.data.wrong", &[("n", d.wrong.len().to_string())]).en());
    }
    // (no finding says why it cannot be told: said here)
    if t.standing == Standing::Unclear {
        for said in t.reasons().into_iter().chain(t.advice().map(|a| a.en())) {
            out.push_str(" · ");
            out.push_str(&said);
        }
    }
    if d.varying > 0 && t.standing != Standing::Unclear {
        out.push_str(&p("trial.data.varying", &[("n", d.varying.to_string())]).en());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(id: u64, key: &str, etag: &str) -> Record {
        let mut r = Record {
            id,
            time: chrono::DateTime::from_timestamp_millis(1_700_000_000_000 + 100 * id as i64)
                .unwrap(),
            method: "PUT".into(),
            kind: "PutObject".into(),
            bucket: Some("b".into()),
            key: Some(key.into()),
            status: Some(200),
            latency_ms: 10.0,
            request_bytes: Some(10).into(),
            ..Default::default()
        };
        r.lists_mut()
            .response_headers
            .push(reqlog::Header::new("etag", etag));
        r
    }

    #[test]
    fn what_was_not_compared_or_is_a_commit_more_is_unclear_not_survived() {
        let crash = sonde_proxy::fault::data_scenario("crash").unwrap();
        let of = |data: Data| verdict(&crash, data, (10, 10));
        let data = |untold: usize, wrong: Vec<Wrong>| Data {
            tried: 2,
            writes: 2,
            objects: 3,
            varying: untold,
            untold,
            stopped: None,
            told: 0,
            wrong,
        };
        assert_eq!(of(data(0, vec![])).standing, Standing::Survived);
        let t = of(data(1, vec![]));
        assert_eq!(t.standing, Standing::Unclear);
        assert!(t.line().contains("would not be seen"), "{}", t.line());
        // a commit more alone: its rows twice, or the same ones written over
        let more = |extra: usize, commits: usize| Wrong {
            extra,
            commits,
            ..Default::default()
        };
        assert_eq!(of(data(0, vec![more(1, 1)])).standing, Standing::Unclear);
        assert_eq!(of(data(0, vec![more(2, 1)])).standing, Standing::Degraded);
        let short = Wrong {
            missing: 1,
            ..more(1, 1)
        };
        assert_eq!(
            of(data(1, vec![more(1, 1), short])).standing,
            Standing::Broke
        );
    }

    /// What a run of a table's writer leaves: data files by UUID, and commits.
    fn table(name: &str, files: usize, commits: &[&str]) -> State {
        // (no two runs' files alike)
        static RUN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let run = RUN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let mut records = Vec::new();
        for i in 0..files {
            let id = records.len() as u64 + 1;
            let key = format!("{name}/t/part-0-6f1d2c3b-0000-4000-8000-{i:012}.parquet");
            records.push(put(id, &key, &format!("{run}-{i}")));
        }
        for c in commits {
            let id = records.len() as u64 + 1;
            records.push(put(id, &format!("{name}/t/{c}"), &format!("{run}-{c}")));
        }
        state(name, &records)
    }

    #[test]
    fn a_tables_files_no_commit_names_are_nobodys_and_a_version_more_is_said() {
        let log = |n: u32| format!("_delta_log/{n:020}.json");
        let names = || ["clean", "crash-1"].map(String::from).to_vec();
        let of = |rules| {
            let runs = [table("clean", 1, &[&log(0)]), table("clean", 1, &[&log(0)])];
            Baseline::of(&runs, names(), rules)
        };
        let base = of(Rules::default());
        // killed between its file and its commit, and run again
        assert!(base.against(&table("crash-1", 2, &[&log(0)])).is_none());
        // killed after its commit: it commits again
        let twice = table("crash-1", 2, &[&log(0), &log(1)]);
        let w = base.against(&twice).unwrap();
        assert_eq!((w.missing, w.different, w.extra, w.commits), (0, 0, 1, 1));
        assert_eq!(w.key.as_deref(), Some("b/{trial}/t/_delta_log/{n}.json"));
        // as the project may say it is right to, or that no file may be over
        let may = Rules {
            may_repeat: vec!["_delta_log/".into()],
            ..Rules::default()
        };
        assert!(of(may).against(&twice).is_none());
        let exact = Rules {
            exact: vec!["t/".into()],
            ..Rules::default()
        };
        assert!(
            of(exact)
                .against(&table("crash-1", 2, &[&log(0)]))
                .unwrap()
                .exact
        );
        // a commit lost is a table's data lost
        assert_eq!(base.against(&table("crash-1", 1, &[])).unwrap().missing, 1);
        // Iceberg: two metadata files of one number are one version
        let meta = |u: u32| format!("metadata/00001-6f1d2c3b-0000-4000-8000-{u:012}.metadata.json");
        let runs = [
            table("clean", 1, &[&meta(1)]),
            table("clean", 1, &[&meta(2)]),
        ];
        let ice = Baseline::of(&runs, names(), Rules::default());
        let tried = table("crash-1", 2, &[&meta(3), &meta(4)]);
        assert!(ice.against(&tried).is_none());
    }

    #[test]
    fn an_id_that_is_all_digits_is_the_id_it_is() {
        let of = |name: &str, id: &str| {
            state(
                name,
                &[put(1, &format!("{name}/items/1797905565.48.{id}.gz"), id)],
            )
        };
        let base = Baseline::of(
            &[of("clean", "6d67cf30b7"), of("clean", "900e29d1f6")],
            ["clean", "crash-1"].map(String::from).to_vec(),
            Rules::default(),
        );
        assert!(base.against(&of("crash-1", "9125564517")).is_none());
        // and in a text, where a number counted is not quoted
        let text =
            |id: &str, n: u32| text_of(format!(r#"{{"run": "{id}", "n": {n}}}"#).as_bytes(), &[]);
        assert_eq!(text("9a3f02c1", 1234567), text("83910274", 1234567));
        assert_ne!(text("9a3f02c1", 1234567), text("9a3f02c1", 2234567));
    }

    fn baseline(rules: Rules) -> Baseline {
        let of = |name: &str| {
            state(
                name,
                &[
                    put(1, &format!("{name}/out/part-1.json"), "a"),
                    put(2, &format!("{name}/out/part-2.json"), "b"),
                    put(3, &format!("{name}/total.json"), "t2"),
                    put(4, &format!("{name}/log.json"), name),
                ],
            )
        };
        let names = ["clean", "clean-2", "crash-1"].map(String::from).to_vec();
        Baseline::of(&[of("clean"), of("clean-2")], names, rules)
    }

    #[test]
    fn data_lost_changed_and_repeated_are_told_apart_and_what_varies_is_not_compared() {
        let base = baseline(Rules::default());
        assert_eq!((base.objects(), base.varying()), (4, 1));
        let left = |keys: &[(&str, &str)]| {
            let rs: Vec<Record> = keys
                .iter()
                .enumerate()
                .map(|(i, (k, e))| put(i as u64 + 1, &format!("crash-1/{k}"), e))
                .collect();
            base.against(&state("crash-1", &rs))
        };
        let whole = [
            ("out/part-7.json", "b"),
            ("out/part-9.json", "a"),
            ("total.json", "t2"),
            ("log.json", "other"),
        ];
        assert_eq!(left(&whole), None);
        let w = left(&whole[1..]).unwrap();
        assert_eq!((w.missing, w.different, w.extra), (1, 0, 0));
        assert_eq!(w.key.as_deref(), Some("b/{trial}/out/part-{n}.json"));
        let mut counted = whole;
        counted[2].1 = "t3";
        let w = left(&counted).unwrap();
        assert_eq!((w.missing, w.different, w.extra), (0, 1, 0));
        assert_eq!(w.by.unwrap().key, "b/crash-1/total.json");
        let more: Vec<_> = whole
            .into_iter()
            .chain([("out/part-8.json", "a")])
            .collect();
        let w = left(&more).unwrap();
        assert_eq!((w.missing, w.different, w.extra), (0, 0, 1));
        let lax = baseline(Rules {
            may_repeat: vec!["out/".into()],
            ..Rules::default()
        });
        let rs: Vec<Record> = more
            .iter()
            .enumerate()
            .map(|(i, (k, e))| put(i as u64 + 1, &format!("crash-1/{k}"), e))
            .collect();
        assert_eq!(lax.against(&state("crash-1", &rs)), None);
    }

    #[test]
    fn a_pattern_is_a_keys_from_any_folder_down() {
        assert!(matches("out/", "etl-clean/out/a/b.json"));
        assert!(matches("state/*.json", "x/state/a.json"));
        assert!(!matches("state/*.json", "x/state/a/b.json"));
        assert!(matches("**/b.json", "x/state/a/b.json"));
        assert!(!matches("out/", "layout/x"));
    }

    #[test]
    fn a_text_reads_alike_whatever_its_runs_name_its_ids_and_its_times() {
        let of = |s: &str| text_of(s.as_bytes(), &["clean", "crash-1"]);
        let a = r#"{"f":"s3://b/clean/part-9b2c1d7e-0a3f-4c55-8e21-77aa01bc9f10","at":"2026-12-01T10:11:12Z","n":3}"#;
        let b = r#"{"f":"s3://b/crash-1/part-3f2504e0-4f89-11d3-9a0c-0305e82c3301","at":"2026-12-02T09:01:02Z","n":3}"#;
        assert_eq!(of(a), of(b));
        assert_ne!(of(a), of(&b.replace("\"n\":3", "\"n\":4")));
        assert_eq!(text_of(&[0xff, 0xfe], &[]), None);
    }

    #[test]
    fn a_crash_is_tried_after_the_writes_a_run_turns_on() {
        let mut rs: Vec<Record> = (1..=40)
            .map(|i| put(i, &format!("clean/out/part-{i}.json"), "x"))
            .collect();
        rs.push(put(41, "clean/_state.json", "s"));
        rs.push(put(42, "clean/_SUCCESS", "s"));
        let (points, n) = points(&rs, 8);
        assert_eq!((points.len(), n), (8, 42));
        let at: Vec<usize> = points.iter().map(|p| p.at).collect();
        assert!(
            at.contains(&1) && at.contains(&41) && at.contains(&42),
            "{at:?}"
        );
        // found again in another run, under its name, whatever came between
        let hit = at_point(points[1].clone(), "crash-2".into());
        let which: Vec<usize> = (1..=42)
            .filter(|i| {
                let mut r = rs[*i - 1].clone();
                r.key = r.key.map(|k| k.replace("clean", "crash-2").into());
                hit(&r)
            })
            .collect();
        assert_eq!(which, [points[1].at]);
    }

    #[test]
    fn a_crash_is_tried_first_where_the_run_shows_a_gap() {
        // ninety files written, ten of them read, deleted and written as one
        let mut rs: Vec<Record> = (1..=90)
            .map(|i| put(i, &format!("clean/in/{i:03}.json"), "x"))
            .collect();
        for i in 91..=100 {
            let mut r = put(i, &format!("clean/in/{:03}.json", i - 90), "x");
            (r.kind, r.method) = ("GetObject".into(), "GET".into());
            r.response_bytes = Some(10).into();
            rs.push(r);
        }
        for i in 101..=110 {
            let mut r = put(i, &format!("clean/in/{:03}.json", i - 100), "x");
            (r.kind, r.method) = ("DeleteObject".into(), "DELETE".into());
            rs.push(r);
        }
        for i in 111..=170 {
            rs.push(put(i, &format!("clean/in/{i:03}.json"), "y"));
        }
        let (points, n) = points(&rs, 5);
        assert_eq!((points.len(), n), (5, 160));
        // (after the tenth delete, the last: a hundredth write)
        assert!(points.iter().any(|p| p.at == 100), "{points:?}");
    }

    #[test]
    fn a_second_run_that_did_all_of_it_again_is_told_alone() {
        let names = ["clean", "crash-1"];
        let run = |name: &str, at: u64, n: u64| -> Vec<Record> {
            (0..n)
                .map(|i| put(at + i, &format!("{name}/out/{i}.bin"), &format!("{at}{i}")))
                .collect()
        };
        let read = |id: u64, kind: &str, key: Option<&str>| {
            let mut r = put(id, key.unwrap_or(""), "x");
            (r.kind, r.method) = (kind.into(), "GET".into());
            r.key = key.map(Into::into);
            r
        };
        let (clean, first) = (run("clean", 1, 6), run("crash-1", 100, 3));
        let again = run("crash-1", 200, 6);
        assert!(on_its_own(&clean, &first, &again, &names));
        // it left out what the first had done
        assert!(!on_its_own(&clean, &first, &again[1..], &names));
        // it read, or listed, what the first had left
        let mut of_first = again.clone();
        of_first.insert(0, read(199, "GetObject", Some("crash-1/out/1.bin")));
        let mut clean_too = clean.clone();
        clean_too.push(read(9, "GetObject", Some("clean/out/1.bin")));
        assert!(!on_its_own(&clean_too, &first, &of_first, &names));
        of_first[0] = read(199, "ListObjectsV2", None);
        clean_too[6] = read(9, "ListObjectsV2", None);
        assert!(!on_its_own(&clean_too, &first, &of_first, &names));
        // the same, once it had written all of it again itself
        of_first[0] = read(399, "ListObjectsV2", None);
        of_first[0].time = again[5].time + chrono::TimeDelta::seconds(9);
        assert!(on_its_own(&clean_too, &first, &of_first, &names));
        // one of the first's that it does not write
        let mut more = first.clone();
        more.push(put(103, "crash-1/out/a-name-of-the-day.bin", "z"));
        assert!(!on_its_own(&clean, &more, &again, &names));
    }

    #[test]
    fn a_text_put_together_in_another_order_is_the_same_unordered() {
        let of = |s: &str| unordered_of(s.as_bytes(), &["clean"]);
        let a = r#"{"shards": {"w1": 3, "w2": 4}, "files": ["a", "b"]}"#;
        let b = r#"{"files": ["b", "a"], "shards": {"w2": 4, "w1": 3}}"#;
        assert_eq!(of(a), of(b));
        assert_ne!(of(a), of(&b.replace('4', "5")));
        assert_eq!(
            of("{\"n\": 1}\n{\"n\": 2}\n"),
            of("{\"n\": 2}\n{\"n\": 1}\n")
        );
        assert_ne!(of("x 1\ny 2\n"), of("x 1\ny 1\n"));
        assert_eq!(unordered_of(&[0xff, 0xfe], &[]), None);
    }

    #[test]
    fn an_object_named_by_chance_is_held_to_its_content_and_its_number() {
        let of = |name: &str, objects: &[(&str, &str, u64)]| {
            let puts: Vec<_> = (objects.iter())
                .map(|(key, etag, _)| put(1, &format!("{name}/{key}"), etag))
                .collect();
            let mut s = state(name, &puts);
            for o in &mut s.objects {
                let of = objects.iter().find(|x| o.key.ends_with(x.0));
                o.size = of.map(|x| x.2);
            }
            s
        };
        let base = |a: &[(&str, &str, u64)], b: &[(&str, &str, u64)]| {
            let names = ["clean", "crash-1"].map(String::from).to_vec();
            Baseline::of(&[of("clean", a), of("clean", b)], names, Rules::default())
        };
        let one = base(
            &[("out/tmpk3j9xab.csv", "a", 100)],
            &[("out/tmpq0f2zcd.csv", "a", 100)],
        );
        let wrong = |b: &Baseline, o: &[(&str, &str, u64)]| b.against(&of("crash-1", o));
        assert_eq!(wrong(&one, &[("out/tmpz8h4wef.csv", "a", 100)]), None);
        // other bytes, or none, under a new name; and none at all
        let w = wrong(&one, &[("out/tmpz8h4wef.csv", "b", 100)]).unwrap();
        assert_eq!((w.missing, w.different, w.extra), (0, 1, 0));
        assert_eq!(wrong(&one, &[]).unwrap().missing, 1);
        // contents that vary: held to about their size, and said not compared
        let vary = base(
            &[("out/tmpk3j9xab.csv", "a", 100)],
            &[("out/tmpq0f2zcd.csv", "b", 100)],
        );
        assert_eq!(vary.untold(), 1);
        assert_eq!(wrong(&vary, &[("out/tmpz8h4wef.csv", "c", 100)]), None);
        assert_eq!(
            wrong(&vary, &[("out/tmpz8h4wef.csv", "c", 0)])
                .unwrap()
                .different,
            1
        );
        // a name both clean runs give is no chance's
        let same = [("out/tmpk3j9xab.csv", "a", 100)];
        let w = wrong(&base(&same, &same), &[("out/tmpq0f2zcd.csv", "b", 0)]).unwrap();
        assert_eq!((w.missing, w.extra), (1, 1));
    }

    #[test]
    fn contents_that_vary_are_held_to_about_their_size() {
        let of = |name: &str, bytes: u64, etag: &str| {
            let mut s = state(name, &[put(1, &format!("{name}/sample.bin"), etag)]);
            s.objects[0].size = Some(bytes);
            s
        };
        let runs = [of("clean", 1000, "a"), of("clean", 1100, "b")];
        let names = ["clean", "crash-1"].map(String::from).to_vec();
        let base = Baseline::of(&runs, names, Rules::default());
        assert_eq!(base.untold(), 1);
        for (bytes, right) in [(990, true), (1500, true), (2200, false), (400, false)] {
            let w = base.against(&of("crash-1", bytes, "c"));
            assert_eq!(w.is_none(), right, "{bytes}");
        }
    }

    fn got(id: u64, op: &str, key: &str) -> Record {
        let mut r = put(id, key, "\"g\"");
        r.method = if op == "DeleteObjects" { "POST" } else { "GET" }.into();
        r.kind = op.into();
        r
    }

    fn listed(id: u64, prefix: &str) -> Record {
        let mut r = got(id, "ListObjectsV2", "");
        r.key = None;
        r.lists_mut().query = vec![("prefix".into(), prefix.into())];
        r
    }

    #[test]
    fn a_folder_named_by_digits_as_an_id_is_reads_as_one() {
        let text = |id: &str| {
            text_of(
                format!("{{\"last\": \"r/db-{id}/wal/12.json\"}}").as_bytes(),
                &[],
            )
        };
        assert_eq!(text("43380037"), text("45b552d9"));
        // a number the program counts with is kept
        let n = |n: &str| text_of(format!("{{\"rows\": {n}}}").as_bytes(), &[]);
        assert_ne!(n("43380037"), n("43380038"));
    }

    #[test]
    fn one_of_each_kind_is_refused_the_middle_one_and_reads_of_its_own_state_first() {
        let mut clean = vec![got(1, "GetObject", "state/ledger.json")];
        clean.extend((2..7).map(|i| put(i, &format!("out/part-{i}.json"), "\"p\"")));
        clean.push(put(7, "state/ledger.json", "\"l\""));
        clean.push(listed(8, "in/"));
        let (all, kinds) = targets(&clean, 8);
        assert_eq!(kinds, 4);
        let ops: Vec<(&str, usize)> = all.iter().map(|t| (t.kind.as_str(), t.nth)).collect();
        // (in the order the run sends them; of five parts, the third)
        assert_eq!(
            ops,
            [
                ("GetObject", 1),
                ("PutObject", 3),
                ("PutObject", 1),
                ("ListObjectsV2", 1)
            ]
        );
        let (two, _) = targets(&clean, 1);
        assert_eq!(two[0].kind, "GetObject");
        // the third part it sends is the one, whatever its name
        let hit = is_target(all[1].clone(), "denied-1".into());
        let ask = |k: &str| {
            hit(&sonde_proxy::fault::Asked::new(
                "PUT",
                "PutObject",
                Some("b"),
                Some(k),
            ))
        };
        let came = ["part-9", "part-4", "part-2", "part-3"].map(|k| ask(&format!("out/{k}.json")));
        assert_eq!(came, [false, false, true, false]);
        assert!(!ask("other/x.json"));
    }

    #[test]
    fn a_folder_named_by_an_id_is_its_runs_own_were_it_all_digits() {
        let own = |prefix: &str| own_folder(prefix, &[], &[]);
        assert!(own("t/45b552d9/in/"));
        assert!(own("t/43380037/in/"));
        assert!(!own("t/in/"));
        assert!(!own("t/2024/in/"));
    }

    #[test]
    fn a_kind_is_read_whole_when_most_of_one_listing_is_read() {
        let kinds = |clean: &[Record]| read_whole(clean, &[], |_| false).len();
        let parts =
            |from: u64| (0..4).map(move |i| put(from + i, &format!("out/{i}.json"), "\"p\""));
        let read = |from: u64, n: u64| {
            (0..n).map(move |i| got(from + i, "GetObject", &format!("out/{i}.json")))
        };
        let mut all: Vec<Record> = parts(1).collect();
        assert_eq!(kinds(&all), 0);
        all.push(listed(5, "out/"));
        all.extend(read(6, 1));
        assert_eq!(kinds(&all), 0, "the newest alone");
        // (one read after each of four listings is still one of each)
        for i in 1..4 {
            all.push(listed(10 + 2 * i, "out/"));
            all.push(got(11 + 2 * i, "GetObject", &format!("out/{i}.json")));
        }
        assert_eq!(kinds(&all), 0);
        all.push(listed(30, "out/"));
        all.extend(read(31, 3));
        assert_eq!(kinds(&all), 1);
        assert!(read_whole(&all, &[], |_| true).is_empty(), "its own folder");
    }

    #[test]
    fn a_refusal_gone_on_from_is_judged_by_what_it_left() {
        let denied = sonde_proxy::fault::data_scenario(sonde_proxy::fault::DENIED).unwrap();
        let of = |w: Wrong| {
            let data = Data {
                tried: 4,
                writes: 4,
                stopped: Some(3),
                wrong: vec![w],
                ..Data::default()
            };
            verdict(&denied, data, (1, 1))
        };
        let more = || Wrong {
            extra: 10,
            refused: Some("DeleteObjects".into()),
            key: Some("b/old/{n}.json".into()),
            ..Wrong::default()
        };
        let left = of(more());
        assert_eq!(left.standing, Standing::Leftovers);
        let said = left.line();
        assert!(said.contains("it stopped with an error in 3"), "{said}");
        assert!(said.contains("leftovers"), "{said}");
        let said_gone = of(Wrong {
            claimed: Some("receipts/p-1041.json".into()),
            ..more()
        });
        assert_eq!(said_gone.standing, Standing::Broke);
        assert!(
            said_gone
                .reasons()
                .concat()
                .contains("receipts/p-1041.json")
        );
        let lost = of(Wrong {
            missing: 1,
            refused: Some("PutObject".into()),
            ..Wrong::default()
        });
        assert_eq!(lost.standing, Standing::Broke);
        assert_eq!(lost.advice().unwrap().key, "trial.advice.denied.write");
        assert!(!lost.line().contains("all the same"), "{}", lost.line());
    }

    #[test]
    fn a_refusal_the_program_told_of_is_no_break() {
        let denied = sonde_proxy::fault::data_scenario("denied").unwrap();
        let lost = |told: bool| Wrong {
            missing: 1,
            refused: Some("PutObject".into()),
            told,
            ..Wrong::default()
        };
        let of = |wrong: Vec<Wrong>| {
            let told = wrong.iter().filter(|w| w.told).count();
            let data = Data {
                tried: 4,
                writes: 4,
                objects: 3,
                stopped: Some(1),
                told,
                wrong,
                ..Data::default()
            };
            verdict(&denied, data, (10, 10))
        };
        let t = of(vec![lost(true), lost(true)]);
        assert_eq!(t.standing, Standing::Told);
        assert!(t.line().contains("said what failed, in 2"), "{}", t.line());
        // one of them in silence is enough, and only it is counted
        let t = of(vec![lost(true), lost(false)]);
        assert_eq!(t.standing, Standing::Broke);
        let why = t.reasons().concat();
        assert!(why.contains("1 of 4 kinds"), "{why}");
    }

    #[test]
    fn what_a_program_prints_of_a_failure_is_heard_whatever_its_numbers() {
        let said = |text: &str| {
            let mut t = Telling::default();
            // (as it comes, a few bytes at a time)
            for piece in text.as_bytes().chunks(7) {
                t.hears(piece);
            }
            t.ends()
        };
        assert!(said("12 files read\nno new prices\n").is_empty());
        let one = said("Traceback (most recent call last):\n  ClientError: AccessDenied");
        assert_eq!(one.len(), 2);
        // what each clean run says too is nothing new
        assert_eq!(
            said("warning: 3 lines failed in 12ms\n"),
            said("warning: 7 lines failed in 9ms\n")
        );
    }

    #[test]
    fn a_mark_written_for_what_a_refused_delete_left_is_a_claim() {
        let mut gone = got(2, "DeleteObjects", "");
        gone.key = None;
        gone.rare_mut().injected = Some("denied".into());
        let mut push = |n: &str, v: &str| {
            let h = reqlog::Header::new(n, v);
            gone.lists_mut().response_headers.push(h);
        };
        push("x-sonde-fault", "denied");
        push(reqlog::DELETE_ERRORS_HEADER, "1");
        push(reqlog::NOT_DELETED_HEADER, "people/p-1041/avatar/1.bin");
        let receipt = put(3, "receipts/p-1041.json", "\"r\"");
        let other = put(3, "receipts/p-2207.json", "\"r\"");
        let at = |rs: &[&Record]| claimed(&rs.iter().map(|r| (*r).clone()).collect::<Vec<_>>());
        assert_eq!(
            at(&[&gone, &receipt]).as_deref(),
            Some("receipts/p-1041.json")
        );
        assert_eq!(at(&[&gone, &other]), None);
        // (written before the delete: no word on it)
        let before = put(1, "receipts/p-1041.json", "\"r\"");
        assert_eq!(at(&[&before, &gone]), None);
    }
}
