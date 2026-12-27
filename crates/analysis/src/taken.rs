//! How much of what a run was told and sent it went on to ask for: of each
//! folder listed, the names its listings gave and the objects the run then
//! asked for by name. (The bytes are [`crate::used`]'s.)

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use reqlog::{Deleted, Record};
use serde::Serialize;

use crate::episode::query;
use crate::phrase::{Phrase, p, plural};

/// The folders told.
const FOLDERS: usize = 10;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Taken {
    /// The names every listing gave, together; the objects they were of,
    /// where the recording says; and those of them asked for by name.
    pub names: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub objects: Option<u64>,
    pub asked: u64,
    pub folders: Vec<Listed>,
    #[serde(skip_serializing_if = "crate::retried::none")]
    pub more: usize,
    pub basis: &'static str,
    pub phrases: Vec<Phrase>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Listed {
    /// `bucket/prefix`, as it was listed.
    pub folder: String,
    /// The requests, and the names they gave.
    pub requests: usize,
    pub names: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub objects: Option<u64>,
    pub asked: u64,
    /// The line that listed it the most.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub place: Option<String>,
}

/// None where no listing said how many it named.
pub(crate) fn taken(records: &[Record], batches: &[(usize, Vec<Deleted>)]) -> Option<Taken> {
    // (one of these for each folder listed, two hundred thousand of them in
    // some runs: what is counted and no more)
    #[derive(Default)]
    struct Of {
        requests: u32,
        names: u64,
        objects: Option<u64>,
        asked: u64,
    }
    fn at(r: &Record) -> (&str, &str) {
        (
            r.bucket.as_deref().unwrap_or(""),
            query(r, "prefix").unwrap_or(""),
        )
    }
    let listings = || {
        records.iter().filter_map(|r| {
            if !reqlog::is_listing(&r.kind) || r.is_error() {
                return None;
            }
            let n = r.header(reqlog::KEYS_HEADER)?.parse::<u64>().ok()?;
            Some((r, n))
        })
    };
    if listings().all(|(_, n)| n == 0) {
        return None;
    }
    let mut place: HashMap<(&str, &str), u32> = HashMap::new();
    let mut each: Vec<Of> = Vec::new();
    for (r, n) in listings() {
        let i = *place.entry(at(r)).or_insert_with(|| {
            each.push(Of::default());
            each.len() as u32 - 1
        });
        let of = &mut each[i as usize];
        of.requests += 1;
        of.names += n;
        if let Some(said) = r.header(reqlog::LISTED_HEADER) {
            let more = r
                .header(reqlog::UNLISTED_HEADER)
                .and_then(|n| n.parse::<u64>().ok());
            *of.objects.get_or_insert(0) += said.lines().count() as u64 + more.unwrap_or(0);
        }
    }
    // (an object is asked for once, in the folder listed nearest above it)
    let lengths: BTreeSet<usize> = place.keys().map(|(_, p)| p.len()).collect();
    let near = |b: &str, k: &str| -> Option<u32> {
        (lengths.iter().rev())
            .filter(|n| **n <= k.len() && k.is_char_boundary(**n))
            .find_map(|n| place.get(&(b, &k[..*n])).copied())
    };
    let mut asked_for: HashSet<u64> = HashSet::new();
    let mut ask = |b: &str, k: &str| {
        if let Some(i) = near(b, k) {
            use std::hash::{BuildHasher, BuildHasherDefault};
            type H = BuildHasherDefault<std::collections::hash_map::DefaultHasher>;
            if asked_for.insert(H::default().hash_one((b, k))) {
                each[i as usize].asked += 1;
            }
        }
    };
    for r in records {
        let Some(b) = r.bucket.as_deref() else {
            continue;
        };
        if let Some(k) = r.key.as_deref()
            && matches!(
                r.kind.as_str(),
                "GetObject" | "HeadObject" | "DeleteObject" | "SelectObjectContent"
            )
            && !r.is_error()
        {
            ask(b, k);
        } else if r.kind == "CopyObject"
            && let Some((b, k)) = crate::stored::copy_source(r)
        {
            ask(&b, &k);
        }
    }
    for (i, keys) in batches {
        for (k, _) in keys {
            ask(records[*i].bucket.as_deref().unwrap_or(""), k);
        }
    }
    let names: u64 = each.iter().map(|f| f.names).sum();
    let asked: u64 = each.iter().map(|f| f.asked).sum();
    let objects = (each.iter().any(|f| f.objects.is_some()))
        .then(|| each.iter().filter_map(|f| f.objects).sum());
    let requests: usize = each.iter().map(|f| f.requests as usize).sum();
    let mut most: Vec<((&str, &str), u32)> = place.iter().map(|(at, i)| (*at, *i)).collect();
    most.sort_unstable_by_key(|(at, i)| (std::cmp::Reverse(each[*i as usize].names), *at));
    let more = most.len().saturating_sub(FOLDERS);
    most.truncate(FOLDERS);
    // the line that listed each of those said the most
    let mut places: HashMap<u32, BTreeMap<Option<String>, usize>> =
        most.iter().map(|(_, i)| (*i, BTreeMap::new())).collect();
    for (r, _) in listings() {
        if let Some(of) = place.get(&at(r)).and_then(|i| places.get_mut(i)) {
            *of.entry(sonde_proxy::callers::edit_place(r)).or_default() += 1;
        }
    }
    let folders: Vec<Listed> = (most.into_iter())
        .map(|((b, prefix), i)| {
            let of = &each[i as usize];
            Listed {
                folder: format!("{b}/{prefix}"),
                requests: of.requests as usize,
                names: of.names,
                objects: of.objects,
                asked: of.asked,
                place: (places.remove(&i).unwrap_or_default().into_iter())
                    .max_by_key(|(_, n)| *n)
                    .and_then(|(p, _)| p),
            }
        })
        .collect();
    let phrases = vec![p(
        "taken.said",
        &[
            ("requests", requests.to_string()),
            ("s", plural(requests)),
            ("names", names.to_string()),
            ("ns", plural(names as usize)),
            ("asked", asked.to_string()),
        ],
    )];
    Some(Taken {
        names,
        objects,
        asked,
        folders,
        more,
        basis: crate::depth::MEASURED,
        text: crate::phrase::en(&phrases),
        phrases,
    })
}
