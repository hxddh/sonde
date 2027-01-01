//! What came to a folder the program lists while the run went on: when each
//! object came, when the program first asked for it, and those it never
//! did. Told by outcome, however the program came to miss one (a cursor by
//! name, a time taken late, a listing it kept): a listing that began after
//! the object was there, others of its kind that came as late or later and
//! were read, and no request of it ever.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use reqlog::{Deleted, Record};
use serde::Serialize;
use sonde_proxy::part::part_of;

use crate::episode::folder_of;
use crate::episode::query;
use crate::phrase::{Phrase, p, plural};
use crate::profile::{end_us, stable, start_us};
use crate::publish::writes_object;

/// The objects followed: a run that writes more under what it lists is told
/// by its first.
const MOST: usize = 200_000;
/// The objects and the listings a chart is given.
const TOLD: usize = 300;
const LOOKS: usize = 200;
const NONE: u32 = u32::MAX;

/// A listing of a folder, from its first page.
struct Look {
    start: i64,
    /// Its request's place.
    of: u32,
    /// It names what lies in the folder itself, not below.
    flat: bool,
}

/// An object that came after its folder was first listed.
struct Obj {
    hash: u64,
    at: i64,
    /// The write that made it, or the listing that first named it, and
    /// which of its names it is.
    from: u32,
    line: u32,
    size: u64,
    /// Its folder's place, and the first listing that was to show it.
    folder: u32,
    shown: Option<i64>,
    /// The first request for it (a read, a copy of it, a delete).
    asked: Option<(i64, u32)>,
    known: bool,
}

/// What a run says of what came to one folder it lists.
pub(crate) struct Folder {
    /// `bucket/prefix`.
    pub name: String,
    /// The listings, µs, and the last of them.
    pub looks: Vec<i64>,
    pub last: u32,
    pub objects: Vec<Object>,
    /// Those a listing was to show, and that were never asked for though
    /// others that came later were.
    pub missed: usize,
    /// Those that came after the last listing: nothing looked for them.
    pub unlooked: usize,
}

pub(crate) struct Object {
    pub key: String,
    pub at: i64,
    pub asked: Option<(i64, u32)>,
    pub fate: Fate,
    /// The request that tells of it: its write, or the listing.
    pub from: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Fate {
    Missed,
    /// It came after the last listing.
    Unlooked,
    /// Never asked for, and nothing says it was to be.
    Left,
    Asked,
}

fn hash(b: &str, k: &str) -> u64 {
    use std::hash::{BuildHasher, BuildHasherDefault};
    BuildHasherDefault::<std::collections::hash_map::DefaultHasher>::default().hash_one((b, k))
}

/// The requests that deal with an object: its body read, a copy made of
/// it, it deleted; asked whether it is there, too.
fn asks(r: &Record) -> bool {
    r.key.is_some()
        && matches!(
            r.kind.as_str(),
            "GetObject"
                | "HeadObject"
                | "SelectObjectContent"
                | "DeleteObject"
                | "GetObjectAttributes"
        )
}

/// What came to each folder the run lists, in the order of their names.
pub(crate) fn came(records: &[Record], batches: &[(usize, Vec<Deleted>)]) -> Vec<Folder> {
    // (no write, and no name a listing kept: nothing to say when it came)
    let tells = |r: &Record| {
        (writes_object(r) && r.key.is_some()) || r.header(reqlog::LISTED_HEADER).is_some()
    };
    if !records.iter().any(tells) {
        return Vec::new();
    }
    let mut looks: HashMap<(&str, &str), Vec<Look>> = HashMap::new();
    // (one that goes on from a key is a look of its own, from a page is not)
    let page = |r: &Record| {
        ["continuation-token", "marker", "key-marker"]
            .iter()
            .any(|q| query(r, q).is_some_and(|v| !v.is_empty()))
    };
    for (i, r) in records.iter().enumerate() {
        if !reqlog::is_listing(&r.kind) || r.is_error() || page(r) {
            continue;
        }
        let at = (
            r.bucket.as_deref().unwrap_or(""),
            query(r, "prefix").unwrap_or(""),
        );
        looks.entry(at).or_default().push(Look {
            start: start_us(r),
            of: i as u32,
            flat: query(r, "delimiter").is_some(),
        });
    }
    if looks.is_empty() {
        return Vec::new();
    }
    let mut folders: Vec<((&str, &str), Vec<Look>)> = looks.into_iter().collect();
    folders.sort_by_key(|(at, _)| *at);
    for (_, all) in &mut folders {
        all.sort_by_key(|l| l.start);
    }
    let place: HashMap<(&str, &str), u32> = (folders.iter().enumerate())
        .map(|(i, (at, _))| (*at, i as u32))
        .collect();
    let lengths: BTreeSet<usize> = folders.iter().map(|((_, p), _)| p.len()).collect();
    // the folder listed that is the nearest above a key, listed before `at`
    let under = |b: &str, k: &str, at: i64| -> Option<u32> {
        lengths
            .iter()
            .rev()
            .filter(|n| **n <= k.len() && k.is_char_boundary(**n))
            .filter_map(|n| Some((*n, *place.get(&(b, &k[..*n]))?)))
            .find(|(n, i)| {
                let all = &folders[*i as usize].1;
                all[0].start < at && all.iter().any(|l| !l.flat || !k[*n..].contains('/'))
            })
            .map(|(_, i)| i)
    };
    // each object's first writing after its folder was listed, and what a
    // listing named that was written since the one before it
    let mut objs: Vec<Obj> = Vec::new();
    let mut cut = false;
    for (i, r) in records.iter().enumerate() {
        if objs.len() >= MOST {
            cut = true;
            break;
        }
        let Some(b) = r.bucket.as_deref() else {
            continue;
        };
        if writes_object(r) {
            let (Some(k), at) = (r.key.as_deref(), end_us(r)) else {
                continue;
            };
            if let Some(folder) = under(b, k, at) {
                objs.push(Obj {
                    hash: hash(b, k),
                    at,
                    from: i as u32,
                    line: NONE,
                    size: r.request_bytes.get().unwrap_or(1),
                    folder,
                    shown: None,
                    asked: None,
                    known: false,
                });
            }
        } else if let Some(said) = r.header(reqlog::LISTED_HEADER) {
            for (n, (k, at, size)) in reqlog::named(said).enumerate() {
                // (a store's clock says whole seconds)
                let at = (at * 1_000_000).min(start_us(r));
                if let Some(folder) = under(b, &k, at) {
                    objs.push(Obj {
                        hash: hash(b, &k),
                        at,
                        from: i as u32,
                        line: n as u32,
                        size,
                        folder,
                        shown: Some(start_us(r)),
                        asked: None,
                        known: false,
                    });
                }
            }
        }
    }
    if objs.is_empty() {
        return Vec::new();
    }
    // (the run's own write of it first: its time is to the microsecond)
    objs.sort_by_key(|o| (o.hash, o.line != NONE, o.at));
    objs.dedup_by_key(|o| o.hash);
    let mut ask = |b: &str, k: &str, at: i64, by: usize| {
        let h = hash(b, k);
        if let Ok(i) = objs.binary_search_by_key(&h, |o| o.hash) {
            let o = &mut objs[i];
            if at < o.at && o.line == NONE {
                // (there, or looked for, before it came: no new object)
                o.known |= !crate::summary::is_miss(&records[by]);
            } else if o.asked.is_none_or(|(t, _)| at < t) {
                o.asked = Some((at, by as u32));
            }
        }
    };
    for (i, r) in records.iter().enumerate() {
        if asks(r) {
            ask(
                r.bucket.as_deref().unwrap_or(""),
                r.key.as_deref().unwrap_or(""),
                start_us(r),
                i,
            );
        } else if matches!(
            r.kind.as_str(),
            "CopyObject" | "UploadPartCopy" | "RenameObject"
        ) && let Some((b, k)) = crate::stored::copy_source(r)
        {
            ask(&b, &k, start_us(r), i);
        }
    }
    for (i, keys) in batches {
        let r = &records[*i];
        for (k, _) in keys {
            ask(r.bucket.as_deref().unwrap_or(""), k, start_us(r), *i);
        }
    }
    // (each listing's names read once: a page is a thousand)
    let mut pages: HashMap<u32, Vec<Cow<str>>> = HashMap::new();
    let mut key = |o: &Obj| -> Cow<str> {
        let r = &records[o.from as usize];
        if o.line == NONE {
            return r.key.as_deref().unwrap_or("").into();
        }
        let page = pages.entry(o.from).or_insert_with(|| {
            let said = r.header(reqlog::LISTED_HEADER).unwrap_or("");
            reqlog::named(said).map(|(k, ..)| k).collect()
        });
        page.get(o.line as usize).cloned().unwrap_or_default()
    };
    let mut by_folder: BTreeMap<u32, Vec<Obj>> = BTreeMap::new();
    for o in objs.into_iter().filter(|o| !o.known) {
        by_folder.entry(o.folder).or_default().push(o);
    }
    let mut out: Vec<Folder> = Vec::new();
    let read = std::cell::OnceCell::new();
    let read = || read.get_or_init(|| reads_of(records, folders.iter().map(|(at, _)| *at)));
    for (f, mut objs) in by_folder {
        let ((b, prefix), looks) = &folders[f as usize];
        objs.sort_by_key(|o| (o.at, o.from, o.line));
        // the first listing sent once it was there
        for o in objs.iter_mut().filter(|o| o.shown.is_none()) {
            let next = looks.partition_point(|l| l.start < o.at);
            o.shown = looks.get(next).map(|l| l.start);
        }
        // (a run's listings alone say what was read of what was there)
        let names: Vec<Cow<str>> = objs.iter().map(&mut key).collect();
        let fates = fates((records, &read), (b, prefix), looks, &objs, &names, cut);
        let count = |x: Fate| fates.iter().filter(|f| **f == x).count();
        out.push(Folder {
            name: format!("{b}/{prefix}"),
            looks: looks.iter().map(|l| l.start).collect(),
            last: looks.last().map_or(0, |l| l.of),
            missed: count(Fate::Missed),
            unlooked: count(Fate::Unlooked),
            objects: (objs.iter().zip(names).zip(&fates))
                .map(|((o, key), fate)| Object {
                    key: key.into_owned(),
                    at: o.at,
                    asked: o.asked,
                    fate: *fate,
                    from: o.from,
                })
                .collect(),
        });
    }
    out
}

/// The requests that read an object of each folder listed, by the folder:
/// a run may list thousands, and each asking of every request was the time
/// of the run by the folders (53.0).
type Reads<'a> = HashMap<(&'a str, &'a str), Vec<u32>>;

fn reads_of<'a>(
    records: &'a [Record],
    folders: impl Iterator<Item = (&'a str, &'a str)>,
) -> Reads<'a> {
    let mut of: Reads = folders.map(|f| (f, Vec::new())).collect();
    let lengths: BTreeSet<usize> = of.keys().map(|(_, p)| p.len()).collect();
    for (i, r) in (records.iter().enumerate()).filter(|(_, r)| r.kind == "GetObject") {
        let (Some(b), Some(k)) = (r.bucket.as_deref(), r.key.as_deref()) else {
            continue;
        };
        for n in lengths.iter().take_while(|n| **n <= k.len()) {
            if k.is_char_boundary(*n)
                && let Some(of) = of.get_mut(&(b, &k[..*n]))
            {
                of.push(i as u32);
            }
        }
    }
    of
}

fn fates<'r>(
    (records, by_folder): (&[Record], &dyn Fn() -> &'r Reads<'r>),
    (b, prefix): (&str, &str),
    looks: &[Look],
    objs: &[Obj],
    names: &[Cow<str>],
    cut: bool,
) -> Vec<Fate> {
    let mut out: Vec<Fate> = (objs.iter())
        .map(|o| {
            if o.asked.is_some() {
                Fate::Asked
            } else {
                Fate::Left
            }
        })
        .collect();
    if cut || objs.iter().all(|o| o.asked.is_some()) {
        return out;
    }
    let mut shapes: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, k) in names.iter().enumerate() {
        shapes.entry(stable(k)).or_default().push(i);
    }
    // the shapes read, of what was there before too, and of how many keys
    let mut read: Option<HashMap<String, HashSet<&str>>> = None;
    let mut reads = |shape: &str| {
        read.get_or_insert_with(|| {
            let mut of: HashMap<String, HashSet<&str>> = HashMap::new();
            let all = by_folder().get(&(b, prefix)).into_iter().flatten();
            for k in all.filter_map(|i| records[*i as usize].key.as_deref()) {
                of.entry(stable(k)).or_default().insert(k);
            }
            of
        })
        .get(shape)
        .map_or(0, HashSet::len)
    };
    for (shape, all) in shapes {
        if all.iter().all(|i| objs[*i].asked.is_some()) {
            continue;
        }
        let mut asked: Vec<usize> = (all.iter().copied())
            .filter(|i| objs[*i].asked.is_some())
            .collect();
        // what came after the last listing, of a kind the program reads
        for i in &all {
            let o = &objs[*i];
            if o.asked.is_none()
                && o.shown.is_none()
                && o.size > 0
                && (!asked.is_empty() || reads(&shape) > 0)
            {
                out[*i] = Fate::Unlooked;
            }
        }
        // (of a kind it read while they were there from the start, and none
        // that came since: held to the others of its folder)
        if asked.is_empty() && reads(&shape) > 2 {
            asked = (0..objs.len())
                .filter(|i| objs[*i].asked.is_some())
                .collect();
        }
        if asked.len() < 3 {
            continue;
        }
        // a program that takes one of a folder after each listing (the
        // newest, the next) leaves the others on purpose
        let mut each: HashMap<(usize, &str), usize> = HashMap::new();
        for i in &asked {
            let at = objs[*i].asked.map_or(0, |(t, _)| t);
            let round = looks.partition_point(|l| l.start <= at);
            *each.entry((round, folder_of(&names[*i]))).or_default() += 1;
        }
        if each.values().all(|n| *n < 2) {
            continue;
        }
        // the last to come of those asked for once each was to be seen
        let mut later: Vec<(i64, i64)> = asked
            .iter()
            .map(|i| (objs[*i].asked.map_or(0, |(t, _)| t), objs[*i].at))
            .collect();
        later.sort_unstable();
        for n in (1..later.len()).rev() {
            later[n - 1].1 = later[n - 1].1.max(later[n].1);
        }
        let mut missed: Vec<usize> = (all.iter().copied())
            .filter(|i| {
                let o = &objs[*i];
                let (None, Some(shown), true) = (o.asked, o.shown, o.size > 0) else {
                    return false;
                };
                // (a table's own log: its reader takes the newest of it, and
                // what that replaced is for no one to read)
                if part_of(&names[*i]).is_some_and(|p| !p.is_guess()) {
                    return false;
                }
                let next = later.partition_point(|(t, _)| *t < shown);
                later.get(next).is_some_and(|(_, came)| *came >= o.at)
            })
            .collect();
        // (told apart by a name in their path: the program chose them)
        let part = |i: usize, n: usize| names[i].split('/').rev().nth(n).map(str::to_string);
        let deep = missed.first().map_or(0, |i| names[*i].split('/').count());
        let chosen = (1..deep).any(|n| {
            let of: HashSet<Option<String>> = asked.iter().map(|i| part(*i, n)).collect();
            missed.iter().all(|i| !of.contains(&part(*i, n)))
        });
        if chosen {
            missed.clear();
        }
        for i in missed {
            out[i] = Fate::Missed;
        }
    }
    out
}

/// What came to the folder a run says the most of ([`crate::why::Why::came`]).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Came {
    /// `bucket/prefix`, as it was listed.
    pub folder: String,
    /// The objects that came once it had been listed; those asked for, those
    /// a listing was to show and the program never asked for, and those that
    /// came after the last listing.
    pub came: usize,
    pub asked: usize,
    #[serde(skip_serializing_if = "crate::retried::none")]
    pub missed: usize,
    #[serde(skip_serializing_if = "crate::retried::none")]
    pub unlooked: usize,
    /// From when one came to when it was asked for: half of them, at most.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wait_ms: Option<f64>,
    /// The listings, in ms from the first request, thinned.
    pub looks: Vec<f64>,
    /// In the order they came, those missed all kept, the rest thinned.
    pub objects: Vec<Arrival>,
    #[serde(skip_serializing_if = "crate::retried::none")]
    pub more: usize,
    /// Other folders listed that objects came to.
    #[serde(skip_serializing_if = "crate::retried::none")]
    pub more_folders: usize,
    pub basis: &'static str,
    pub phrases: Vec<Phrase>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Arrival {
    pub key: String,
    pub came_ms: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asked_ms: Option<f64>,
    pub fate: Fate,
    /// The request that tells it came, and the first for it.
    pub from: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by: Option<u64>,
}

/// None where nothing came to a folder listed, or nothing that did was the
/// program's to read.
pub(crate) fn told(records: &[Record], folders: Vec<Folder>, start: i64) -> Option<Came> {
    let mut folders: Vec<Folder> = (folders.into_iter())
        .filter(|f| f.objects.iter().any(|o| o.fate != Fate::Left))
        .collect();
    folders.sort_by_key(|f| std::cmp::Reverse((f.missed, f.unlooked, f.objects.len())));
    let more_folders = folders.len().saturating_sub(1);
    let f = folders.into_iter().next()?;
    let ms = |us: i64| ((us - start) as f64 / 100.0).round() / 10.0;
    let came = f.objects.len();
    let count = |x: Fate| f.objects.iter().filter(|o| o.fate == x).count();
    let (asked, missed, unlooked) = (count(Fate::Asked), f.missed, f.unlooked);
    let mut waits: Vec<i64> = (f.objects.iter())
        .filter_map(|o| Some((o.asked?.0 - o.at).max(0)))
        .collect();
    waits.sort_unstable();
    let wait_ms = waits
        .get(waits.len() / 2)
        .map(|w| (*w as f64 / 100.0).round() / 10.0);
    let step = |n: usize, most: usize| n.div_ceil(most).max(1);
    let looks = f
        .looks
        .iter()
        .step_by(step(f.looks.len(), LOOKS))
        .map(|t| ms(*t))
        .collect();
    // (every one missed, as far as they fit; the others every so many)
    let others = came - missed;
    let every = step(others, TOLD.saturating_sub(missed).max(TOLD / 3));
    let (mut n, mut lost) = (0, 0);
    let objects: Vec<Arrival> = (f.objects.iter())
        .filter(|o| {
            if o.fate == Fate::Missed {
                lost += 1;
                return lost <= TOLD;
            }
            n += 1;
            (n - 1) % every == 0
        })
        .map(|o| Arrival {
            key: o.key.clone(),
            came_ms: ms(o.at),
            asked_ms: o.asked.map(|(t, _)| ms(t)),
            fate: o.fate,
            from: records[o.from as usize].id,
            by: o.asked.map(|(_, i)| records[i as usize].id),
        })
        .collect();
    let mut phrases = vec![p(
        "came.said",
        &[
            ("n", came.to_string()),
            ("s", plural(came)),
            ("folder", f.name.clone()),
            ("asked", asked.to_string()),
        ],
    )];
    if missed > 0 {
        phrases.push(p("came.missed", &[("n", missed.to_string())]));
    }
    if unlooked > 0 {
        phrases.push(p("came.unlooked", &[("n", unlooked.to_string())]));
    }
    if let Some(w) = wait_ms {
        phrases.push(p("came.wait", &[("ms", sonde_fmt::duration(w))]));
    }
    Some(Came {
        folder: f.name,
        came,
        asked,
        missed,
        unlooked,
        wait_ms,
        looks,
        more: came - objects.len(),
        objects,
        more_folders,
        basis: crate::depth::MEASURED,
        text: crate::phrase::en(&phrases),
        phrases,
    })
}
