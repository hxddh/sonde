//! What must hold for a run to have been right, and that nothing in the
//! run makes sure of: no one else wrote a key between its read and its
//! write, each new name sorts after the last one, … A premise is no
//! mistake: a program with one writer may take it for granted. It is said
//! with the lines that rest on it, what breaks it and what would make sure
//! of it, apart from the findings, and fails nothing.

use std::collections::{BTreeMap, HashMap, HashSet};

use reqlog::{Deleted, Record};
use serde::Serialize;

use crate::came::{Fate, Folder};
use crate::episode::{Tables, header, query};
use crate::phrase::{Phrase, p, plural};
use crate::profile::{end_us, stable, start_us};
use crate::publish::writes_object;
use crate::tables::{Guard, Table};
use sonde_proxy::fault::{Condition, condition_of};
use sonde_proxy::part::Format;

/// The premises said, and the windows drawn.
const SAID: usize = 12;
const WINDOWS: usize = 60;

/// What is taken for granted. In the order they are said: those whose
/// breaking gives wrong data unseen first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    /// No one else commits to the table meanwhile (54.0).
    OneWriter,
    /// An object read in pieces was the same one for each of them.
    OneVersion,
    /// What another wrote under a key says all that this write would have.
    TakenAsDone,
    /// Each new key sorts after the last one seen.
    InOrder,
    /// No one wrote the key between its read and the write back.
    Alone,
    /// No one made the key between the look and the write.
    StillMissing,
    /// What came after the last listing is someone else's to read.
    NothingAfter,
    /// What a listing named a moment after it was stored is no one's in use.
    NoOnesInUse,
    /// The object deleted was the one read.
    SameDeleted,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Premise {
    pub kind: Kind,
    /// How often the run rested on it, and on how many keys.
    pub times: usize,
    pub keys: usize,
    /// The first of the keys, `bucket/key` (a listing's folder).
    pub key: String,
    /// The line that looked, and the one that went by what it saw.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub looked: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub acted: Option<String>,
    /// The first of the requests that acted.
    pub at: u64,
    /// How long it had to hold: half of the times, and the longest.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window_ms: Option<[f64; 2]>,
    /// What must hold, what breaks it, how to make sure of it; and the
    /// three as phrases.
    pub text: String,
    pub breaks: String,
    pub ensure: String,
    pub phrases: Vec<Phrase>,
    /// The trial that breaks it on purpose (`--trial=NAME`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trial: Option<&'static str>,
}

/// From a look at a key to the write (or delete) that went by it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Window {
    pub key: String,
    pub kind: Kind,
    pub from_ms: f64,
    pub to_ms: f64,
    /// Another write of the key was answered in it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub broken: bool,
    /// The write held to a condition: nothing to take for granted.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub held: bool,
    pub look: u64,
    pub act: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Premises {
    pub premises: Vec<Premise>,
    #[serde(skip_serializing_if = "crate::retried::none")]
    pub more: usize,
    /// The longest first; those another write broke before all.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub windows: Vec<Window>,
    #[serde(skip_serializing_if = "crate::retried::none")]
    pub more_windows: usize,
    pub basis: &'static str,
    pub phrases: Vec<Phrase>,
    pub text: String,
}

/// One place the run rested on a premise.
pub(crate) struct Rest<'a> {
    kind: Kind,
    look: Option<&'a Record>,
    act: &'a Record,
    /// What it is of, where that is not `act`'s own object (none kept for
    /// each of a hundred thousand edits).
    of: Option<String>,
    broken: bool,
    held: bool,
}

impl Rest<'_> {
    fn key(&self) -> String {
        self.of.clone().unwrap_or_else(|| name(self.act))
    }
    /// Whether the run saw it not hold, and nothing it sent kept it.
    fn went(&self) -> bool {
        self.broken && !self.held
    }
}

fn name(r: &Record) -> String {
    format!(
        "{}/{}",
        r.bucket.as_deref().unwrap_or(""),
        r.key.as_deref().unwrap_or("")
    )
}

fn looks(r: &Record) -> bool {
    r.key.is_some()
        && matches!(r.kind.as_str(), "GetObject" | "HeadObject")
        && (!r.is_error() || crate::summary::is_miss(r))
        && query(r, "versionId").is_none()
}

fn refused(r: &Record) -> bool {
    r.status == Some(412) && condition_of(r) == Some(Condition::Create) && r.key.is_some()
}

/// What the run rests on, key by key.
fn of_keys(records: &[Record]) -> Vec<Rest<'_>> {
    let changes = |r: &Record| {
        writes_object(r) || refused(r) || (r.kind == "DeleteObject" && crate::left::made(r))
    };
    // (half of each hash, and the names where two are alike)
    let mut order: Vec<(u32, u32)> = (records.iter().enumerate())
        .filter(|(_, r)| looks(r) || changes(r))
        .map(|(i, r)| (crate::profile::object_of(r) as u32, i as u32))
        .collect();
    let at = |i: u32| &records[i as usize];
    let names = |i: u32| (at(i).bucket.as_deref(), at(i).key.as_deref());
    order.sort_unstable_by(|a, b| {
        (a.0.cmp(&b.0))
            .then_with(|| names(a.1).cmp(&names(b.1)))
            .then_with(|| (start_us(at(a.1)), at(a.1).id).cmp(&(start_us(at(b.1)), at(b.1).id)))
    });
    let mut out: Vec<Rest> = Vec::new();
    for object in order.chunk_by(|a, b| a.0 == b.0 && names(a.1) == names(b.1)) {
        if object.len() < 2 && !refused(at(object[0].1)) {
            continue;
        }
        let of = || object.iter().map(|x| at(x.1));
        // the last look at it that nothing has gone by yet
        let mut look: Option<&Record> = None;
        let mut pieces: Vec<&Record> = Vec::new();
        for (n, r) in of().enumerate() {
            if looks(r) {
                look = Some(r);
                if r.kind == "GetObject" && !r.is_error() && header(r, "range").is_some() {
                    pieces.push(r);
                }
                continue;
            }
            if refused(r) {
                // read since, by whoever: what is there was looked at
                let read = (of().skip(n + 1)).any(|x| x.kind == "GetObject" && !x.is_error());
                if !read {
                    out.push(Rest {
                        kind: Kind::TakenAsDone,
                        look: None,
                        act: r,
                        of: None,
                        broken: false,
                        held: false,
                    });
                }
                continue;
            }
            let Some(l) = look.take() else { continue };
            // (sent before the look was answered: not by what it said)
            if start_us(r) < end_us(l) {
                continue;
            }
            let missing = crate::summary::is_miss(l);
            let kind = match (r.kind.as_str(), missing) {
                ("DeleteObject", true) => continue,
                ("DeleteObject", false) => Kind::SameDeleted,
                (_, true) => Kind::StillMissing,
                (_, false) => Kind::Alone,
            };
            if watched(l, r, of()) {
                continue;
            }
            let broken = of().any(|x| {
                x.id != r.id
                    && writes_object(x)
                    && end_us(x) > start_us(l)
                    && end_us(x) < end_us(r)
                    && start_us(x) >= start_us(l)
            });
            out.push(Rest {
                kind,
                look: Some(l),
                act: r,
                of: None,
                broken,
                held: condition_of(r).is_some(),
            });
        }
        // pieces of one object, each its own request, none held to a version
        let free: Vec<&&Record> = (pieces.iter())
            .filter(|r| header(r, "if-match").is_none() && header(r, "if-range").is_none())
            .collect();
        let apart: HashSet<&str> = free.iter().filter_map(|r| header(r, "range")).collect();
        if let ([first, .., last], true) = (free.as_slice(), apart.len() > 1) {
            let broken = of().any(|x| {
                writes_object(x) && end_us(x) > start_us(first) && end_us(x) < end_us(last)
            });
            out.push(Rest {
                kind: Kind::OneVersion,
                look: Some(first),
                act: last,
                of: None,
                broken,
                held: false,
            });
        }
    }
    out
}

/// Whether the look `l` was a thread's that only watches the object, not that
/// of the writer of `r`: it began in another function, and looked at it
/// twice with no write between.
fn watched<'a>(l: &Record, r: &Record, of: impl Iterator<Item = &'a Record>) -> bool {
    use sonde_proxy::callers::{apart, thread_of};
    if !apart(l, r) {
        return false;
    }
    let thread = thread_of(l);
    let mut again = false;
    for x in of {
        if !looks(x) {
            again = false;
        } else if thread_of(x) == thread {
            if again {
                return true;
            }
            again = true;
        }
    }
    false
}

fn place_listed(r: &Record) -> (&str, &str) {
    (
        r.bucket.as_deref().unwrap_or(""),
        query(r, "prefix").unwrap_or(""),
    )
}

/// The places listed from some way before the last name seen there: for what
/// came late (49.0). Of names made as the one it starts from is (a log's
/// `_last_checkpoint` sorts after every commit).
fn looks_back(records: &[Record]) -> HashSet<(&str, &str)> {
    // each place, and each start of a name there: the last of them so far,
    // each time it moved
    let mut seen: HashMap<((&str, &str), String), Vec<(i64, String)>> = HashMap::new();
    let start = |k: &str, prefix: &str| -> String {
        let own = k.strip_prefix(prefix).unwrap_or(k);
        own.chars().take_while(|c| !c.is_ascii_digit()).collect()
    };
    let mut out = HashSet::new();
    let mut listings: Vec<&Record> = (records.iter())
        .filter(|r| reqlog::is_listing(&r.kind) && !r.is_error())
        .collect();
    if !(listings.iter()).any(|r| query(r, "start-after").is_some_and(|a| !a.is_empty())) {
        return out;
    }
    listings.sort_by_key(|r| (start_us(r), r.id));
    for r in listings {
        let at = place_listed(r);
        if out.contains(&at) {
            continue;
        }
        if let Some(after) = query(r, "start-after").filter(|a| !a.is_empty())
            && let Some(names) = seen.get(&(at, start(after, at.1)))
            && let Some((_, last)) = names.iter().rev().find(|(t, _)| *t <= start_us(r))
            && last.as_str() > after
        {
            out.insert(at);
        }
        let Some(said) = r.header(reqlog::LISTED_HEADER) else {
            continue;
        };
        for (k, ..) in reqlog::named(said) {
            let names = seen.entry((at, start(&k, at.1))).or_default();
            if names
                .last()
                .is_none_or(|(_, last)| k.as_ref() > last.as_str())
            {
                names.push((end_us(r), k.into_owned()));
            }
        }
    }
    out
}

/// What a run rests on by its requests alone: all but what came to its
/// folders ([`premises`]).
pub(crate) fn rests<'a>(records: &'a [Record], batches: &[(usize, Vec<Deleted>)]) -> Vec<Rest<'a>> {
    let mut rests = of_keys(records);
    let behind = looks_back(records);
    for r in records {
        // (from a key, not from a page; one that starts at its folder's own)
        if reqlog::is_listing(&r.kind)
            && !r.is_error()
            && query(r, "continuation-token").is_none_or(str::is_empty)
            && let Some(after) = query(r, "start-after").filter(|a| !a.is_empty())
            && !query(r, "prefix").unwrap_or("").starts_with(after)
            && !behind.contains(&place_listed(r))
        {
            rests.push(Rest {
                kind: Kind::InOrder,
                look: None,
                act: r,
                of: Some(format!(
                    "{}/{}",
                    r.bucket.as_deref().unwrap_or(""),
                    query(r, "prefix").unwrap_or("")
                )),
                broken: false,
                held: false,
            });
        }
    }
    rests.extend(in_use(records, batches));
    rests
}

/// Whether a name holds a UUID, with its dashes or without: 32 hex digits.
fn holds_uuid(s: &str) -> bool {
    let mut digits = 0;
    s.bytes().any(|b| {
        digits = match b {
            b if b.is_ascii_hexdigit() => digits + 1,
            b'-' => digits,
            _ => 0,
        };
        digits >= 32
    })
}

/// Whether a rest is on a file of a table's own, or on one of a name no one
/// else would make beside them: how a format's library writes, and whether
/// its commits are safe is said of the table ([`crate::tables`]).
fn of_table(r: &Rest, logs: &Tables, roots: &[String]) -> bool {
    if logs.store_of(r.act).is_some() {
        return true;
    }
    if r.kind == Kind::InOrder {
        return crate::episode::log_of(r.act).is_some();
    }
    let path = r.key();
    let key = path.split_once('/').map_or("", |(_, k)| k);
    if r.of.is_none() && logs.table_of(r.act).is_some() {
        return true;
    }
    let Some(rest) = roots.iter().find_map(|t| path.strip_prefix(t.as_str())) else {
        return false;
    };
    // (a temporary name, a folder's marker, a file of the log's folder)
    let own = |s: &str| s.starts_with(['.', '_']);
    rest.split('/').any(own) || key.ends_with('/') || holds_uuid(rest)
}

/// None where the run rests on nothing it does not make sure of itself.
/// `start` in µs: the first request's.
pub(crate) fn premises<'a>(
    records: &'a [Record],
    mut rests: Vec<Rest<'a>>,
    came: &[Folder],
    tables: &[&Table],
    start: i64,
) -> Option<Premises> {
    let mut roots: Vec<String> = Vec::new();
    if !rests.is_empty() || !came.is_empty() {
        let logs = Tables::of(&records.iter().collect::<Vec<_>>());
        roots = (logs
            .places()
            .chain(tables.iter().map(|t| format!("{}/", t.name))))
        .collect();
        // (one read in pieces and seen written between them is said, whatever
        // the name; two that made a table's own file at once are its library's)
        let mixed = |r: &Rest| r.kind == Kind::OneVersion && r.went();
        rests.retain(|r| mixed(r) || !of_table(r, &logs, &roots));
        // (what it wrote itself under a name of its own is no one else's to write)
        let pieces = |r: &Rest| r.kind == Kind::OneVersion && !r.went() && holds_uuid(&r.key());
        if rests.iter().any(pieces) {
            let made: HashSet<(Option<&str>, Option<&str>)> = (records.iter())
                .filter(|r| writes_object(r))
                .map(|r| (r.bucket.as_deref(), r.key.as_deref()))
                .collect();
            rests.retain(|r| {
                !pieces(r) || !made.contains(&(r.act.bucket.as_deref(), r.act.key.as_deref()))
            });
        }
    }
    let theirs = |f: &Folder| roots.iter().any(|t| f.name.starts_with(t.as_str()));
    for f in came.iter().filter(|f| f.unlooked > 0 && !theirs(f)) {
        for _ in f.objects.iter().filter(|o| o.fate == Fate::Unlooked) {
            rests.push(Rest {
                kind: Kind::NothingAfter,
                look: None,
                act: &records[f.last as usize],
                of: Some(f.name.clone()),
                broken: false,
                held: false,
            });
        }
    }
    let ms = |us: i64| ((us - start) as f64 / 100.0).round() / 10.0;
    // (the sixty said are picked before any key is copied: a window for
    // each of a hundred thousand edits)
    let span = |r: &Rest| {
        let l = r.look?;
        let from = match r.kind {
            Kind::OneVersion => start_us(l),
            _ => end_us(l),
        };
        Some((from, end_us(r.act)))
    };
    let mut picked: Vec<(&Rest, &Record, (i64, i64))> = (rests.iter())
        .filter(|r| r.kind != Kind::NoOnesInUse)
        .filter_map(|r| Some((r, r.look?, span(r)?)))
        .collect();
    picked.sort_by_key(|(r, _, (from, to))| {
        (!r.went(), r.held, std::cmp::Reverse(to - from), r.act.id)
    });
    let more_windows = picked.len().saturating_sub(WINDOWS);
    picked.truncate(WINDOWS);
    let windows: Vec<Window> = (picked.into_iter())
        .map(|(r, l, (from, to))| Window {
            key: r.key(),
            kind: r.kind,
            from_ms: ms(from),
            to_ms: ms(to),
            broken: r.went(),
            held: r.held,
            look: l.id,
            act: r.act.id,
        })
        .collect();
    let place = sonde_proxy::callers::edit_place;
    let mut groups: BTreeMap<(Kind, Option<String>, Option<String>, String), Vec<&Rest>> =
        BTreeMap::new();
    for r in rests.iter().filter(|r| !r.held) {
        let shape = match (r.look.and_then(place), place(r.act)) {
            // (a line's own keys are one premise, whatever their names)
            (l, Some(a)) => (r.kind, l, Some(a), String::new()),
            (l, None) => (r.kind, l, None, stable(&r.key())),
        };
        groups.entry(shape).or_default().push(r);
    }
    let mut premises: Vec<Premise> = (groups.into_iter())
        .map(|((kind, looked, acted, _), all)| premise(kind, looked, acted, &all, came))
        .collect();
    premises.extend(tables.iter().filter_map(|t| one_writer(t)));
    if premises.is_empty() && windows.is_empty() {
        return None;
    }
    premises.sort_by(|a, b| {
        (a.kind.cmp(&b.kind))
            .then(b.times.cmp(&a.times))
            .then(a.key.cmp(&b.key))
    });
    Some(said(premises, windows, more_windows, false))
}

/// `elsewhere`: some are said among the findings, as broken.
fn said(
    premises: Vec<Premise>,
    windows: Vec<Window>,
    more_windows: usize,
    elsewhere: bool,
) -> Premises {
    let n = premises.len();
    let phrases = match n {
        0 if elsewhere => vec![p("premise.found", &[])],
        0 => vec![p("premise.none", &[])],
        _ => vec![p("premise.said", &[("n", n.to_string()), ("s", plural(n))])],
    };
    Premises {
        more: 0,
        premises,
        windows,
        more_windows,
        basis: crate::depth::MEASURED,
        text: crate::phrase::en(&phrases),
        phrases,
    }
}

impl Premises {
    /// As many as are said, the others counted.
    fn cut(mut self) -> Premises {
        self.more = self.premises.len().saturating_sub(SAID);
        self.premises.truncate(SAID);
        self
    }

    /// Without those a finding says broke: it is said there, as a mistake.
    pub(crate) fn without(self, broke: &HashSet<Kind>) -> Option<Premises> {
        let n = self.premises.len();
        let premises: Vec<Premise> = (self.premises.into_iter())
            .filter(|x| !broke.contains(&x.kind))
            .collect();
        let fewer = premises.len() < n;
        (!premises.is_empty() || !self.windows.is_empty())
            .then(|| said(premises, self.windows, self.more_windows, fewer).cut())
    }
}

/// The premises findings say broke.
pub(crate) fn broke<'a>(kinds: impl Iterator<Item = &'a str>) -> HashSet<Kind> {
    kinds
        .filter_map(|k| {
            Some(match k {
                "obs.rmw" => Kind::Alone,
                "obs.raced" => Kind::StillMissing,
                "obs.mixedread" => Kind::OneVersion,
                "obs.latekeys" => Kind::InOrder,
                _ => return None,
            })
        })
        .collect()
}

/// Deletes of what a listing named and the run never read or wrote, of
/// objects stored so lately that whoever stored them may not be done.
fn in_use<'a>(records: &'a [Record], batches: &[(usize, Vec<Deleted>)]) -> Vec<Rest<'a>> {
    /// Stored less than this before it was deleted.
    const FRESH_S: i64 = 3600;
    let gone = crate::publish::deleted(records, batches);
    if gone.is_empty() {
        return Vec::new();
    }
    let mut stored: HashMap<(&str, String), (i64, usize)> = HashMap::new();
    let wanted: HashSet<(&str, &str)> = gone.iter().map(|(_, b, k)| (*b, *k)).collect();
    for (i, r) in records.iter().enumerate() {
        let (Some(b), Some(said)) = (r.bucket.as_deref(), r.header(reqlog::LISTED_HEADER)) else {
            continue;
        };
        for (k, at, _) in reqlog::named(said).filter(|(_, at, _)| *at > 0) {
            if wanted.contains(&(b, k.as_ref())) {
                stored.insert((b, k.into_owned()), (at, i));
            }
        }
    }
    if stored.is_empty() {
        return Vec::new();
    }
    for r in records.iter().filter(|r| r.key.is_some() && !r.is_error()) {
        if matches!(r.kind.as_str(), "GetObject" | "HeadObject") {
            let at = (
                r.bucket.as_deref().unwrap_or(""),
                r.key.as_deref().unwrap_or("").to_string(),
            );
            stored.remove(&at);
        }
    }
    let copied: HashSet<(String, String)> = (records.iter())
        .filter(|r| writes_object(r))
        .filter_map(crate::stored::copy_source)
        .collect();
    (gone.into_iter())
        .filter_map(|(i, b, k)| {
            let (at, l) = stored.get(&(b, k.to_string()))?;
            let act = &records[i];
            (act.time.timestamp() - at < FRESH_S
                && !copied.contains(&(b.to_string(), k.to_string())))
            .then(|| Rest {
                kind: Kind::NoOnesInUse,
                look: Some(&records[*l]),
                act,
                of: Some(format!("{b}/{k}")),
                broken: false,
                held: false,
            })
        })
        .collect()
}

/// A table whose commits nothing in the store holds apart.
fn one_writer(t: &Table) -> Option<Premise> {
    if t.guard != Guard::None {
        return None;
    }
    let args = [
        ("key", t.name.clone()),
        ("format", t.format.name().to_string()),
        ("n", t.free.to_string()),
        ("of", t.commits.to_string()),
        ("s", plural(t.commits)),
    ];
    let (holds, breaks) = match t.format {
        Format::Hudi => ("premise.oneWriter.lock", "premise.oneWriter.lock.breaks"),
        _ => ("premise.oneWriter", "premise.oneWriter.breaks"),
    };
    let phrases = vec![
        p(holds, &args),
        p(breaks, &[]),
        p(
            match t.format {
                Format::Delta => "premise.oneWriter.ensure.delta",
                Format::Iceberg => "premise.oneWriter.ensure.iceberg",
                Format::Hudi => "premise.oneWriter.ensure.hudi",
                Format::Paimon => "premise.oneWriter.ensure.paimon",
                Format::Lance => "premise.oneWriter.ensure.lance",
                _ => "premise.oneWriter.ensure",
            },
            &[],
        ),
    ];
    Some(Premise {
        kind: Kind::OneWriter,
        times: t.free,
        keys: 1,
        key: t.name.clone(),
        looked: None,
        acted: t.place.clone(),
        at: t.first_free?,
        window_ms: None,
        text: phrases[0].en(),
        breaks: phrases[1].en(),
        ensure: phrases[2].en(),
        phrases,
        trial: None,
    })
}

fn premise(
    kind: Kind,
    looked: Option<String>,
    acted: Option<String>,
    all: &[&Rest],
    came: &[Folder],
) -> Premise {
    let first = (all.iter())
        .min_by_key(|r| (start_us(r.act), r.act.id))
        .unwrap_or(&all[0]);
    let keys: HashSet<(u64, Option<&str>)> = (all.iter())
        .map(|r| match r.of.as_deref() {
            Some(k) => (0, Some(k)),
            None => (crate::profile::object_of(r.act), None),
        })
        .collect();
    let mut long: Vec<f64> = (all.iter())
        .filter_map(|r| Some((end_us(r.act) - end_us(r.look?)).max(0) as f64 / 1000.0))
        .collect();
    long.sort_by(f64::total_cmp);
    let window_ms = long.last().map(|most| [long[long.len() / 2], *most]);
    let n = all.len();
    let key = first.key();
    let mut args = vec![
        ("key", key.clone()),
        ("n", n.to_string()),
        ("s", plural(n)),
        ("k", keys.len().to_string()),
        ("ks", plural(keys.len())),
    ];
    if let Some([_, most]) = window_ms {
        args.push(("most", sonde_fmt::duration(most)));
    }
    if kind == Kind::NothingAfter {
        let looks = came
            .iter()
            .find(|f| f.name == key)
            .map_or(0, |f| f.looks.len());
        args.push(("looks", looks.to_string()));
        args.push(("ls", plural(looks)));
    }
    let (holds, breaks, ensure, trial) = match kind {
        Kind::OneWriter => unreachable!("said of a table (one_writer)"),
        Kind::OneVersion => (
            "premise.oneVersion",
            "premise.oneVersion.breaks",
            "premise.oneVersion.ensure",
            Some("other-writer"),
        ),
        Kind::TakenAsDone => (
            "premise.takenAsDone",
            "premise.takenAsDone.breaks",
            "premise.takenAsDone.ensure",
            None,
        ),
        Kind::InOrder => (
            "premise.inOrder",
            "premise.inOrder.breaks",
            "premise.inOrder.ensure",
            Some("late-object"),
        ),
        Kind::Alone => (
            "premise.alone",
            "premise.alone.breaks",
            "premise.alone.ensure",
            Some("other-writer"),
        ),
        Kind::StillMissing => (
            "premise.stillMissing",
            "premise.stillMissing.breaks",
            "premise.stillMissing.ensure",
            None,
        ),
        Kind::NothingAfter => (
            "premise.nothingAfter",
            "premise.nothingAfter.breaks",
            "premise.nothingAfter.ensure",
            Some("new-file"),
        ),
        Kind::NoOnesInUse => (
            "premise.noOnesInUse",
            "premise.noOnesInUse.breaks",
            "premise.noOnesInUse.ensure",
            None,
        ),
        Kind::SameDeleted => (
            "premise.sameDeleted",
            "premise.sameDeleted.breaks",
            "premise.sameDeleted.ensure",
            Some("other-writer"),
        ),
    };
    let phrases = vec![p(holds, &args), p(breaks, &[]), p(ensure, &[])];
    Premise {
        kind,
        times: n,
        keys: keys.len(),
        key,
        looked,
        acted,
        at: first.act.id,
        window_ms,
        text: phrases[0].en(),
        breaks: phrases[1].en(),
        ensure: phrases[2].en(),
        phrases,
        trial,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two pieces of an object of a name no one else would make, and it
    /// written before them, between them or not at all.
    #[test]
    fn a_name_of_its_own_is_no_promise_the_run_saw_broken() {
        let rec = |id: u64, method: &str, kind: &str, key: &str| {
            let mut r = Record {
                id,
                time: chrono::DateTime::from_timestamp(1_700_000_000 + id as i64, 0).unwrap(),
                method: method.into(),
                kind: kind.into(),
                bucket: Some("b".into()),
                key: Some(key.into()),
                status: Some(200),
                latency_ms: 5.0,
                ..Default::default()
            };
            if method == "GET" {
                let range = format!("bytes={}-{}", id * 10, id * 10 + 9);
                (r.lists_mut().request_headers).push(reqlog::Header::new("Range", range));
            }
            r
        };
        let said = |key: &str, wrote: u64| {
            let mut rs = vec![
                rec(2, "GET", "GetObject", key),
                rec(4, "GET", "GetObject", key),
            ];
            rs.push(rec(wrote, "PUT", "PutObject", key));
            rs.sort_by_key(|r| r.id);
            let start = start_us(&rs[0]);
            let of = premises(&rs, rests(&rs, &[]), &[], &[], start)?;
            Some((of.premises[0].kind, of.windows[0].broken))
        };
        let own = "in/45b57830-3fc9-4b50-8e13-7f26a844d400.parquet";
        assert_eq!(said(own, 1), None);
        assert_eq!(said(own, 3), Some((Kind::OneVersion, true)));
        assert_eq!(said("in/a.parquet", 1), Some((Kind::OneVersion, false)));
        // in a table's folder too
        let table = "_delta_log/00000000000000000001.json";
        let part = "part-00000-45b57830-3fc9-4b50-8e13-7f26a844d400.parquet";
        let mut rs = vec![rec(1, "PUT", "PutObject", table)];
        for (id, method, kind) in [
            (2, "GET", "GetObject"),
            (3, "PUT", "PutObject"),
            (4, "GET", "GetObject"),
        ] {
            rs.push(rec(id, method, kind, part));
        }
        let start = start_us(&rs[0]);
        let of = |rs: &[Record]| premises(rs, rests(rs, &[]), &[], &[], start).is_some();
        assert!(of(&rs));
        rs.remove(2);
        assert!(!of(&rs));
        // two tasks that both find a partition's own file missing, and make it
        let own = "p=1/.hoodie_partition_metadata";
        let miss = |id| Record {
            status: Some(404),
            ..rec(id, "HEAD", "HeadObject", own)
        };
        let two = vec![
            rec(1, "PUT", "PutObject", ".hoodie/20261112093000123.commit"),
            miss(2),
            Record {
                latency_ms: 2_000.0,
                ..rec(3, "PUT", "PutObject", own)
            },
            rec(4, "PUT", "PutObject", own),
        ];
        assert!(rests(&two, &[]).iter().any(Rest::went));
        let said = premises(&two, rests(&two, &[]), &[], &[], start);
        assert!(said.is_none(), "{said:?}");
    }
}
