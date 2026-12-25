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

use crate::episode::{common_folder, folder_of, query};
use crate::left::made;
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
    matches!(
        word,
        "manifest.json" | "manifest" | "latest" | "latest.json" | "latest.txt" | "current"
    )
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
fn deleted<'a>(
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
            folder = Some(common_folder(folder, &format!("{b}/{k}")));
        }
        let Some(folder) = folder else { continue };
        // the replacement may be among what was written since they were read
        if writes.partition_point(|w| sent(w) < from) < next {
            continue;
        }
        // what the program wrote next, until it deletes again
        let Some(first) = writes.get(next).map(&sent) else {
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
        let beside: Vec<usize> = (after.iter().copied())
            .filter(|w| folder_of(&place(w)) == folder)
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
    let mut control: Vec<usize> = Vec::new();
    for (i, r) in records.iter().enumerate() {
        if let (Some(b), Some(k)) = (r.bucket.as_deref(), r.key.as_deref())
            && (is_marker(k) || is_pointer(k))
            && writes_object(r)
        {
            control.push(i);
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
        // a marker before any data speaks for data still to come; a pointer
        // before any may be a plan of it
        if before.is_empty() && is_pointer(k) {
            continue;
        }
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
            if before.is_empty() || before.contains(&kind(&i)) {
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
