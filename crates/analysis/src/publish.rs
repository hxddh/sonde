//! The order a program publishes in, where the order is what keeps its data
//! whole: what replaces an object written before the object is deleted, and
//! a marker (`_SUCCESS`) or a pointer (`latest.json`) written once what it
//! speaks for is there. A run where nothing failed shows the gap all the
//! same: from the requests' times alone.
//!
//! Read by the findings (`obs.deletedfirst`, `obs.earlymarker`), by the crash
//! trial (the writes it ends the program after first) and by the chart of
//! the order.

use std::collections::{HashMap, HashSet};

use reqlog::{Deleted, Record};
use serde::Serialize;

use crate::episode::{Tables, common_folder, folder_of, query};
use crate::left::made;
use crate::phrase::{Phrase, p, plural};
use crate::profile::{end_us, start_us};

/// How long after the last write it covers a marker's folder may still be
/// written to as the same publishing: later, it is another job's.
const SAME_JOB_US: i64 = 5_000_000;

/// Objects deleted before what was made of them was written.
#[derive(Debug, Clone, Default)]
pub struct Gap {
    /// By their places in the records: the reads of what was deleted, the
    /// deletes, and the writes after them.
    pub reads: Vec<usize>,
    pub deletes: Vec<usize>,
    pub writes: Vec<usize>,
    /// The objects deleted, the folder they are in (`bucket/a/`) and the
    /// bytes read of them.
    pub objects: usize,
    pub folder: String,
    pub bytes: u64,
}

/// A marker written before what it speaks for.
#[derive(Debug, Clone)]
pub struct Early {
    pub marker: usize,
    /// The writes of its folder not done when it was sent.
    pub late: Vec<usize>,
}

/// Whether a request writes an object whole, and the store made it.
pub fn writes_object(r: &Record) -> bool {
    r.key.is_some()
        && matches!(
            r.kind.as_str(),
            "PutObject" | "CopyObject" | "CompleteMultipartUpload" | "RenameObject"
        )
        && made(r)
}

fn name_of(key: &str) -> &str {
    &key[key.rfind('/').map_or(0, |i| i + 1)..]
}

/// Whether a key's name says that what is beside it is whole.
pub fn is_marker(key: &str) -> bool {
    let name = name_of(key).to_ascii_lowercase();
    let word = name.trim_start_matches(['_', '.']);
    let word = word.split_once('.').map_or(word, |(w, _)| w);
    matches!(
        word,
        "success" | "done" | "complete" | "completed" | "committed" | "ready" | "finished"
    )
}

/// Whether a key's name says that it names what is to be read.
pub fn is_pointer(key: &str) -> bool {
    let name = name_of(key).to_ascii_lowercase();
    let word = name.trim_start_matches('_');
    matches!(word, "manifest.json" | "manifest" | "manifest.txt") || is_current(key)
}

/// Whether a key's name says that it names the version to be read now: what
/// it names has to be there, where a manifest may be a plan.
pub(crate) fn is_current(key: &str) -> bool {
    let name = name_of(key).to_ascii_lowercase();
    let word = name.trim_start_matches('_');
    let word = word
        .strip_suffix(".json")
        .or_else(|| word.strip_suffix(".txt"))
        .unwrap_or(word);
    matches!(word, "latest" | "current")
}

/// Whether a key is data a reader looks for: no marker, no name a reader
/// passes over (`_metadata`, `.part.crc`), none of a folder of work.
fn is_data(key: &str) -> bool {
    !is_marker(key) && !is_pointer(key) && !key.split('/').any(|part| part.starts_with(['_', '.']))
}

fn extension(key: &str) -> &str {
    name_of(key).rsplit_once('.').map_or("", |(_, e)| e)
}

/// The keys the run's deletes took, with the place of each one's request.
pub(crate) fn deleted<'a>(
    records: &'a [Record],
    batches: &'a [(usize, Vec<Deleted>)],
) -> Vec<(usize, &'a str, &'a str)> {
    let mut out: Vec<(usize, &str, &str)> = records
        .iter()
        .enumerate()
        .filter(|(_, r)| r.kind == "DeleteObject" && made(r) && query(r, "versionId").is_none())
        .filter_map(|(i, r)| Some((i, r.bucket.as_deref()?, r.key.as_deref()?)))
        .collect();
    for (i, keys) in batches {
        let r = &records[*i];
        let Some(b) = r.bucket.as_deref().filter(|_| made(r)) else {
            continue;
        };
        let failed = r.not_deleted();
        if failed.unnamed {
            continue;
        }
        out.extend(
            keys.iter()
                .filter(|(k, version)| version.is_none() && !failed.stands(k))
                .map(|(k, _)| (*i, b, k.as_str())),
        );
    }
    out.sort_by_key(|(i, ..)| (start_us(&records[*i]), *i));
    out
}

/// Where the run read objects, deleted them, and only then wrote what it
/// made of them. A write of anything between the reads and the deletes may
/// be the replacement, and no gap is said.
pub fn deleted_first(records: &[Record], batches: &[(usize, Vec<Deleted>)]) -> Vec<Gap> {
    let gone = deleted(records, batches);
    if gone.is_empty() {
        return Vec::new();
    }
    #[derive(Default)]
    struct Key {
        reads: Vec<usize>,
        /// Copied elsewhere by the store before it was deleted.
        copied: bool,
        /// The run wrote it itself: work of its own, made again when run again.
        own: bool,
        by: Option<usize>,
    }
    let mut keys: HashMap<(&str, &str), Key> = gone
        .iter()
        .map(|(_, b, k)| ((*b, *k), Key::default()))
        .collect();
    let mut writes: Vec<usize> = Vec::new();
    let copied: Vec<(String, String)> = records
        .iter()
        .filter(|r| writes_object(r))
        .filter_map(crate::stored::copy_source)
        .collect();
    for (b, k) in &copied {
        if let Some(key) = keys.get_mut(&(b.as_str(), k.as_str())) {
            key.copied = true;
        }
    }
    for (i, r) in records.iter().enumerate() {
        if writes_object(r) {
            writes.push(i);
        }
        let (Some(b), Some(k)) = (r.bucket.as_deref(), r.key.as_deref()) else {
            continue;
        };
        if let Some(key) = keys.get_mut(&(b, k)) {
            if r.kind == "GetObject" && made(r) {
                key.reads.push(i);
            } else if writes_object(r) {
                key.own = true;
                key.by = Some(i);
            }
        }
    }
    writes.sort_by_key(|i| (start_us(&records[*i]), *i));
    let sent = |i: &usize| start_us(&records[*i]);
    let mut out: Vec<Gap> = Vec::new();
    // the deletes no write was sent between are one step of the program
    let step = |d: &(usize, &str, &str)| writes.partition_point(|w| sent(w) < sent(&d.0));
    for of in gone.chunk_by(|a, b| step(a) == step(b)) {
        let next = step(&of[0]);
        let mut gap = Gap::default();
        let (mut from, mut folder, mut own) = (i64::MAX, None, false);
        let mut named: HashSet<(&str, &str)> = HashSet::new();
        let mut lines: HashSet<Vec<String>> = HashSet::new();
        for (d, b, k) in of {
            let key = &keys[&(*b, *k)];
            let at = sent(d);
            // (read before it was deleted: what the program made something of)
            let reads: Vec<usize> = (key.reads.iter().copied())
                .filter(|i| end_us(&records[*i]) <= at)
                .collect();
            if reads.is_empty() || key.copied || !named.insert((b, k)) {
                continue;
            }
            from = from.min(reads.iter().map(&sent).min().unwrap_or(at));
            gap.bytes += (reads.iter())
                .map(|i| records[*i].response_bytes.get().unwrap_or(0))
                .sum::<u64>();
            gap.reads.extend(reads);
            if gap.deletes.last() != Some(d) {
                gap.deletes.push(*d);
            }
            gap.objects += 1;
            own |= key.own;
            lines.extend(key.by.map(|w| sonde_proxy::callers::path(&records[w])));
            folder = Some(common_folder(folder, &format!("{b}/{k}")));
        }
        let Some(folder) = folder else { continue };
        // the replacement may be among what was written since they were read
        if writes.partition_point(|w| sent(w) < from) < next {
            continue;
        }
        // what the program wrote next, until it deletes again
        let Some(first) = writes.get(next).map(sent) else {
            continue;
        };
        let again = gone.partition_point(|d| sent(&d.0) <= first);
        let until = gone.get(again).map_or(i64::MAX, |d| sent(&d.0));
        let after: Vec<usize> = (writes[next..].iter().copied())
            .take_while(|w| sent(w) < until)
            .collect();
        let place = |w: &usize| {
            let r = &records[*w];
            let (b, k) = (r.bucket.as_deref(), r.key.as_deref());
            format!("{}/{}", b.unwrap_or(""), k.unwrap_or(""))
        };
        // (the next of its own, by the way through the program that wrote those: a round of a
        // probe, not what was made of them)
        let beside: Vec<usize> = (after.iter().copied())
            .filter(|w| folder_of(&place(w)) == folder)
            .filter(|w| {
                let way = sonde_proxy::callers::path(&records[*w]);
                !own || way.is_empty() || !lines.contains(&way)
            })
            .collect();
        let written: u64 = (after.iter())
            .map(|w| match records[*w].kind.as_str() {
                "PutObject" => records[*w].request_bytes.get().unwrap_or(0),
                // (its size is in no record: it had parts)
                "CompleteMultipartUpload" => u64::MAX / 4096,
                _ => 0,
            })
            .fold(0, u64::saturating_add);
        gap.writes = if !beside.is_empty() {
            beside
        } else if !own && gap.bytes > 0 && written >= gap.bytes / 2 {
            // elsewhere, and as much as was read: what was made of it
            after
        } else {
            continue;
        };
        gap.folder = folder;
        out.push(gap);
    }
    out
}

/// Markers and pointers sent before the writes of their folder were done.
pub fn early(records: &[Record]) -> Vec<Early> {
    // the last write of each marker: the ones before it speak for less
    let mut last: HashMap<(&str, &str), usize> = HashMap::new();
    let mut first: HashMap<(&str, &str), i64> = HashMap::new();
    let mut control: Vec<usize> = Vec::new();
    for (i, r) in records.iter().enumerate() {
        if let (Some(b), Some(k)) = (r.bucket.as_deref(), r.key.as_deref())
            && (is_marker(k) || is_pointer(k))
            && writes_object(r)
        {
            control.push(i);
            let begun = first.entry((b, k)).or_insert(i64::MAX);
            *begun = start_us(r).min(*begun);
            let at = last.entry((b, k)).or_insert(i);
            if start_us(&records[*at]) <= start_us(r) {
                *at = i;
            }
        }
    }
    if last.is_empty() {
        return Vec::new();
    }
    // each folder's data, by the folder itself and those above it that have
    // a marker
    let marked: HashSet<(&str, &str)> = last.keys().map(|(b, k)| (*b, folder_of(k))).collect();
    let mut data: HashMap<(&str, &str), Vec<usize>> = HashMap::new();
    for (i, r) in records.iter().enumerate() {
        let (Some(b), Some(k)) = (r.bucket.as_deref(), r.key.as_deref()) else {
            continue;
        };
        if !writes_object(r) || is_marker(k) || is_pointer(k) {
            continue;
        }
        for (at, _) in k.match_indices('/') {
            let folder = &k[..=at];
            if is_data(&k[at + 1..]) && marked.contains(&(b, folder)) {
                data.entry((b, folder)).or_default().push(i);
            }
        }
    }
    let mut out = Vec::new();
    for ((b, k), marker) in &last {
        let (m, folder) = (&records[*marker], folder_of(k));
        let Some(of) = data.get(&(*b, folder)).filter(|_| !folder.is_empty()) else {
            continue;
        };
        let sent = start_us(m);
        let mut by_time = of.clone();
        by_time.sort_by_key(|i| (start_us(&records[*i]), *i));
        // what of the folder was sent before it, by folder and kind of file
        let kind = |i: &usize| {
            let key = records[*i].key.as_deref().unwrap_or("");
            (folder_of(key), extension(key))
        };
        let before: HashSet<(&str, &str)> = (by_time.iter())
            .filter(|i| start_us(&records[**i]) <= sent)
            .map(&kind)
            .collect();
        // a marker before any data speaks for data still to come; a manifest
        // before any may be a plan of it
        if before.is_empty() && is_pointer(k) && !is_current(k) {
            continue;
        }
        // a pointer to the current version, written before any version was and
        // not after the last: each time ahead of the version it names, which
        // has a folder of its own
        let ahead = is_current(k) && start_us(&records[by_time[0]]) >= first[&(*b, *k)];
        let mut until = end_us(m);
        let mut late = Vec::new();
        for i in by_time {
            let r = &records[i];
            if end_us(r) <= sent {
                continue;
            }
            if start_us(r) > until + SAME_JOB_US {
                break;
            }
            if ahead || before.is_empty() || before.contains(&kind(&i)) {
                until = until.max(end_us(r));
                late.push(i);
            }
        }
        let Some(done) = late.iter().map(|i| end_us(&records[*i])).max() else {
            continue;
        };
        // another marker of the folder, or of one above it, written once all
        // was there is the one readers go by
        let covered = control.iter().any(|i| {
            let c = &records[*i];
            let above = c
                .key
                .as_deref()
                .is_some_and(|c| folder.starts_with(folder_of(c)));
            above && c.bucket.as_deref() == Some(*b) && start_us(c) >= done
        });
        if !covered {
            out.push(Early {
                marker: *marker,
                late,
            });
        }
    }
    out.sort_by_key(|e| (start_us(&records[e.marker]), e.marker));
    out
}

/// The steps told, the stretches of each and the gaps; the rest are counted.
const STEPS: usize = 10;
pub(crate) const SPANS: usize = 24;

/// The order a run published in: what it wrote, what it deleted and the
/// markers it put, each over the run's time, and the stretches in which a
/// crash leaves what it should not.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Publishing {
    /// In the order each began.
    pub steps: Vec<Step>,
    #[serde(skip_serializing_if = "is_zero")]
    pub more_steps: usize,
    /// None where the order is right.
    pub gaps: Vec<Risk>,
    /// The tables it committed to: their versions, and what keeps two
    /// writers apart (54.0). Their files are in no step.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tables: Vec<crate::tables::Table>,
    #[serde(skip_serializing_if = "is_zero")]
    pub more_tables: usize,
    /// What each table rests on is of every one, drawn or not.
    #[serde(skip)]
    pub undrawn: Vec<crate::tables::Table>,
    pub basis: &'static str,
    pub phrases: Vec<Phrase>,
    pub text: String,
}

/// What a step does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Does {
    Write,
    /// A marker, or a pointer to the current version.
    Mark,
    Delete,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Step {
    pub does: Does,
    /// The shape of the folder, or of a marker's key (`b/out/hour={n}/`).
    pub on: String,
    pub requests: usize,
    /// The line that sent the most of them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub place: Option<String>,
    /// When it was at it: neighbours put together.
    pub spans: Vec<Span>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Span {
    pub from_ms: f64,
    pub to_ms: f64,
}

/// A stretch of time in which a crash leaves what it should not.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Risk {
    /// `gone`: deleted, and what replaces it not written yet. `early`: the
    /// marker is there, and not all it speaks for.
    #[serde(rename = "as")]
    pub what: What,
    pub from_ms: f64,
    pub to_ms: f64,
    /// The objects not there meanwhile.
    pub objects: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum What {
    Gone,
    Early,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

/// Stretches as at most `most`, the nearest put together first.
pub(crate) fn joined(mut spans: Vec<(i64, i64)>, most: usize) -> Vec<(i64, i64)> {
    spans.sort_unstable();
    joined_in_order(spans.into_iter(), most)
}

/// [`joined`] of spans already in the order they start.
pub(crate) fn joined_in_order(
    spans: impl Iterator<Item = (i64, i64)>,
    most: usize,
) -> Vec<(i64, i64)> {
    let mut out: Vec<(i64, i64)> = Vec::new();
    for (a, b) in spans {
        match out.last_mut().filter(|l| a <= l.1) {
            Some(l) => l.1 = l.1.max(b),
            None => out.push((a, b)),
        }
    }
    if out.len() > most {
        let mut between: Vec<i64> = out.windows(2).map(|w| w[1].0 - w[0].1).collect();
        between.sort_unstable();
        // (the widest `most - 1` stay)
        let near = between[between.len() - most];
        let mut kept: Vec<(i64, i64)> = Vec::new();
        for (a, b) in out {
            match kept.last_mut().filter(|l| a - l.1 <= near) {
                Some(l) => l.1 = b,
                None => kept.push((a, b)),
            }
        }
        out = kept;
    }
    out
}

/// [`Publishing`] of a run that commits to a table, puts a marker beside its
/// data, or whose deletes come before what replaces them; none of any
/// other. `start` in µs: the first request's. `formats`: a request of it is
/// a table format's.
pub fn publishing(records: &[Record], start: i64, formats: bool) -> Option<Publishing> {
    let mut tables = Vec::new();
    if formats {
        let logs = Tables::of(&records.iter().collect::<Vec<_>>());
        tables = crate::tables::tables(records, &logs, start);
    }
    // (what is in a table's folder is drawn as its versions)
    let roots: Vec<(String, String)> = (tables.iter())
        .filter_map(|t| t.name.split_once('/'))
        .map(|(b, root)| (b.to_string(), format!("{root}/")))
        .collect();
    let ordered = steps(records, start, &roots);
    if tables.is_empty() {
        return ordered;
    }
    let mut out = ordered.unwrap_or_else(|| Publishing {
        steps: Vec::new(),
        more_steps: 0,
        gaps: Vec::new(),
        tables: Vec::new(),
        more_tables: 0,
        undrawn: Vec::new(),
        basis: crate::depth::MEASURED,
        phrases: Vec::new(),
        text: String::new(),
    });
    let n: usize = tables.iter().map(|t| t.commits).sum();
    let free: usize = tables.iter().map(|t| t.free).sum();
    if !out.phrases.is_empty() {
        out.phrases.push(p("publish.and", &[]));
    }
    out.phrases.push(p(
        "publish.tables",
        &[
            ("n", n.to_string()),
            ("s", plural(n)),
            ("m", tables.len().to_string()),
            ("ms", plural(tables.len())),
        ],
    ));
    if let Some(ms) = (tables.iter().filter_map(|t| t.waited_ms)).max_by(f64::total_cmp) {
        let time = sonde_fmt::duration(ms);
        out.phrases
            .push(p("publish.tables.waited", &[("time", time)]));
    }
    if free > 0 {
        out.phrases
            .push(p("publish.tables.free", &[("n", free.to_string())]));
    }
    out.text = crate::phrase::en(&out.phrases);
    (out.tables, out.undrawn) = crate::tables::told(tables);
    out.more_tables = out.undrawn.len();
    Some(out)
}

/// The steps outside any table, and the gaps.
fn steps(records: &[Record], start: i64, roots: &[(String, String)]) -> Option<Publishing> {
    let of_table = |r: &Record| {
        (roots.iter()).any(|(b, root)| {
            r.bucket.as_deref() == Some(b)
                && (r.key.as_deref()).is_some_and(|k| k.starts_with(root.as_str()))
        })
    };
    let marks = |r: &Record| (r.key.as_deref()).is_some_and(|k| is_marker(k) || is_pointer(k));
    let deletes = |r: &Record| matches!(r.kind.as_str(), "DeleteObject" | "DeleteObjects");
    let marked = (records.iter()).any(|r| writes_object(r) && marks(r) && !of_table(r));
    if !marked && !records.iter().any(deletes) {
        return None;
    }
    let batches = crate::detect::batch_deletes(records);
    let (gone, early) = (deleted_first(records, &batches), early(records));
    // the folder of the keys a DeleteObjects names: its request has none
    let taken: HashMap<usize, String> = (batches.iter())
        .filter_map(|(i, keys)| {
            let b = records[*i].bucket.as_deref()?;
            let all = keys.iter().fold(None, |folder, (k, _)| {
                Some(common_folder(folder, &format!("{b}/{k}")))
            });
            Some((*i, all?))
        })
        .collect();
    drop(batches);
    if gone.is_empty() && early.is_empty() {
        // (a marker is told of beside data alone: a state file written over
        // and over publishes nothing)
        let mut data = (records.iter()).filter(|r| writes_object(r) && !marks(r) && !of_table(r));
        if !marked || data.next().is_none() {
            return None;
        }
    }
    let ms = |us: i64| ((us - start) as f64 / 100.0).round() / 10.0;
    #[derive(Default)]
    struct Of {
        requests: usize,
        spans: Vec<(i64, i64)>,
        places: HashMap<String, usize>,
    }
    let mut of: HashMap<(Does, String), Of> = HashMap::new();
    // (a folder's shape is reckoned once: a million writes are of a few)
    let mut shapes: HashMap<String, String> = HashMap::new();
    for (i, r) in records.iter().enumerate() {
        let does = if of_table(r) {
            continue;
        } else if deletes(r) && made(r) {
            Does::Delete
        } else if writes_object(r) {
            if marks(r) { Does::Mark } else { Does::Write }
        } else {
            continue;
        };
        let at = match does {
            Does::Mark => {
                let (b, k) = (r.bucket.as_deref(), r.key.as_deref());
                format!("{}/{}", b.unwrap_or(""), k.unwrap_or(""))
            }
            _ => (taken.get(&i).cloned()).unwrap_or_else(|| crate::profile::folder_of(r)),
        };
        let shape = match shapes.get(&at) {
            Some(s) => s.clone(),
            None => {
                let s = crate::profile::stable(&at);
                if shapes.len() < 10_000 {
                    shapes.insert(at, s.clone());
                }
                s
            }
        };
        let step = of.entry((does, shape)).or_default();
        step.requests += 1;
        step.spans.push((start_us(r), end_us(r)));
        if step.spans.len() >= 4096 {
            step.spans = joined(std::mem::take(&mut step.spans), 1024);
        }
        if let Some(place) = sonde_proxy::callers::edit_place(r) {
            *step.places.entry(place).or_default() += 1;
        }
    }
    let mut steps: Vec<Step> = of
        .into_iter()
        .map(|((does, on), s)| Step {
            does,
            on,
            requests: s.requests,
            place: (s.places.into_iter())
                .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(&a.0)))
                .map(|(p, _)| p),
            spans: joined(s.spans, SPANS)
                .into_iter()
                .map(|(a, b)| Span {
                    from_ms: ms(a),
                    to_ms: ms(b),
                })
                .collect(),
        })
        .collect();
    // the markers and the deletes first, then the largest
    steps.sort_by(|a, b| {
        ((a.does == Does::Write).cmp(&(b.does == Does::Write)))
            .then_with(|| b.requests.cmp(&a.requests))
            .then_with(|| a.on.cmp(&b.on))
    });
    // (the data is what the order is of: half the rows are its)
    let control = steps.iter().filter(|s| s.does != Does::Write).count();
    let data = steps.len() - control;
    let shown = control.min(STEPS.saturating_sub(data.min(STEPS / 2)));
    let more_steps = steps.len().saturating_sub(shown + data.min(STEPS - shown));
    let writes = steps.split_off(control);
    steps.truncate(shown);
    steps.extend(writes.into_iter().take(STEPS - shown));
    steps.sort_by(|a, b| {
        (a.spans[0].from_ms.total_cmp(&b.spans[0].from_ms)).then_with(|| a.on.cmp(&b.on))
    });
    let until = |of: &[usize]| {
        of.iter()
            .map(|i| end_us(&records[*i]))
            .max()
            .unwrap_or(start)
    };
    let mut gaps: Vec<Risk> = (gone.iter())
        .map(|g| Risk {
            what: What::Gone,
            from_ms: ms(start_us(&records[g.deletes[0]])),
            to_ms: ms(until(&g.writes)),
            objects: g.objects,
        })
        .chain(early.iter().map(|e| Risk {
            what: What::Early,
            from_ms: ms(end_us(&records[e.marker])),
            to_ms: ms(until(&e.late)),
            objects: e.late.len(),
        }))
        .collect();
    let longest = |a: &Risk, b: &Risk| (b.to_ms - b.from_ms).total_cmp(&(a.to_ms - a.from_ms));
    gaps.sort_by(longest);
    let first = gaps.first().map(|g| g.what);
    let said = gaps.iter().filter(|g| Some(g.what) == first).count();
    let phrases = vec![match gaps.first() {
        Some(g) => p(
            match g.what {
                What::Gone => "publish.gone",
                What::Early => "publish.early",
            },
            &[
                ("n", said.to_string()),
                ("s", plural(said)),
                ("time", sonde_fmt::duration(g.to_ms - g.from_ms)),
                ("m", g.objects.to_string()),
                ("ms", plural(g.objects)),
            ],
        ),
        None => p("publish.right", &[]),
    }];
    gaps.truncate(SPANS);
    gaps.sort_by(|a, b| a.from_ms.total_cmp(&b.from_ms));
    Some(Publishing {
        steps,
        more_steps,
        gaps,
        tables: Vec::new(),
        more_tables: 0,
        undrawn: Vec::new(),
        basis: crate::depth::MEASURED,
        text: crate::phrase::en(&phrases),
        phrases,
    })
}
