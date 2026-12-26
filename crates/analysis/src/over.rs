//! Which of a run's writes took the place of another of them, by the line
//! that wrote first and the line that wrote over it, and what of it was
//! never read before it was gone.

use std::collections::BTreeMap;

use reqlog::Record;
use serde::Serialize;

use crate::phrase::{Phrase, p, plural};
use crate::profile::{end_us, start_us};
use crate::publish::writes_object;

/// The groups told; the writes of the rest are counted.
const GROUPS: usize = 12;

/// What was of the write whose place was taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Was {
    /// Gone with other contents in its place, and never read by the run.
    Unread,
    /// Read before.
    Read,
    /// Nothing lost: the same contents, or none said to tell by.
    Same,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Over {
    /// The writes whose place another took, and those of them never read.
    pub writes: usize,
    pub unread: usize,
    /// The keys written more than once.
    pub keys: usize,
    /// Those of writes never read first, then by how many.
    pub groups: Vec<Group>,
    #[serde(skip_serializing_if = "crate::retried::none")]
    pub more: usize,
    pub basis: &'static str,
    pub phrases: Vec<Phrase>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Group {
    /// The line that wrote first, and the one that wrote over it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub then: Option<String>,
    /// The shape of their folder.
    pub on: String,
    /// The first of the keys, `bucket/key`.
    pub key: String,
    pub was: Was,
    pub writes: usize,
    /// Those of two at once: the second sent before the first was answered.
    #[serde(skip_serializing_if = "crate::retried::none")]
    pub at_once: usize,
}

/// None where no write took another's place.
pub(crate) fn over(records: &[Record]) -> Option<Over> {
    let reads = |r: &Record| {
        r.key.is_some()
            && matches!(r.kind.as_str(), "GetObject" | "SelectObjectContent")
            && !r.is_error()
    };
    let ends = |r: &Record| r.kind == "DeleteObject" && crate::left::made(r);
    // (half of each hash, and the names where two are alike)
    let mut order: Vec<(u32, u32)> = (records.iter().enumerate())
        .filter(|(_, r)| writes_object(r) || reads(r) || ends(r))
        .map(|(i, r)| (crate::profile::object_of(r) as u32, i as u32))
        .collect();
    let name = |i: u32| {
        let r = &records[i as usize];
        (r.bucket.as_deref(), r.key.as_deref())
    };
    order.sort_unstable_by(|a, b| {
        let at = |i: u32| (end_us(&records[i as usize]), records[i as usize].id);
        (a.0.cmp(&b.0))
            .then_with(|| name(a.1).cmp(&name(b.1)))
            .then_with(|| at(a.1).cmp(&at(b.1)))
    });
    let mut keys = 0;
    let mut read_at: Vec<i64> = Vec::new();
    let mut groups: BTreeMap<(Was, Option<String>, Option<String>, String), Group> =
        BTreeMap::new();
    for object in order.chunk_by(|a, b| a.0 == b.0 && name(a.1) == name(b.1)) {
        if object.len() < 2 {
            continue;
        }
        let of = || object.iter().map(|x| &records[x.1 as usize]);
        read_at.clear();
        read_at.extend(of().filter(|r| reads(r)).map(start_us));
        read_at.sort_unstable();
        let mut last: Option<&Record> = None;
        let mut any = false;
        for r in of() {
            if reads(r) {
                continue;
            }
            if ends(r) {
                last = None;
                continue;
            }
            let Some(a) = last.replace(r) else { continue };
            any = true;
            // (a read counts where it was sent while the first was there)
            let next = read_at.partition_point(|t| *t < end_us(a));
            let read = read_at.get(next).is_some_and(|t| *t < end_us(r));
            let said = (crate::run::content_of(a), crate::run::content_of(r));
            let was = match said {
                _ if read => Was::Read,
                (Some(x), Some(y)) if x != y => Was::Unread,
                _ => Was::Same,
            };
            let place = sonde_proxy::callers::edit_place;
            let on = crate::profile::stable(&crate::profile::folder_of(r));
            let (first, then) = (place(a), place(r));
            let g = groups
                .entry((was, first.clone(), then.clone(), on.clone()))
                .or_insert_with(|| Group {
                    first,
                    then,
                    on,
                    key: format!(
                        "{}/{}",
                        r.bucket.as_deref().unwrap_or(""),
                        r.key.as_deref().unwrap_or("")
                    ),
                    was,
                    writes: 0,
                    at_once: 0,
                });
            g.writes += 1;
            g.at_once += usize::from(start_us(r) < end_us(a));
        }
        keys += usize::from(any);
    }
    if groups.is_empty() {
        return None;
    }
    let mut groups: Vec<Group> = groups.into_values().collect();
    groups.sort_by(|a, b| {
        (a.was, std::cmp::Reverse(a.writes), &a.key).cmp(&(
            b.was,
            std::cmp::Reverse(b.writes),
            &b.key,
        ))
    });
    let writes: usize = groups.iter().map(|g| g.writes).sum();
    let lost = || groups.iter().filter(|g| g.was == Was::Unread);
    let unread: usize = lost().map(|g| g.writes).sum();
    let mut phrases = vec![p(
        "over.said",
        &[
            ("n", writes.to_string()),
            ("s", plural(writes)),
            ("keys", keys.to_string()),
            ("ks", plural(keys)),
        ],
    )];
    if unread == 0 {
        phrases.push(p("over.kept", &[]));
    } else {
        phrases.push(p(
            "over.unread",
            &[
                ("n", unread.to_string()),
                ("were", if unread == 1 { "was" } else { "were" }.into()),
            ],
        ));
        let at_once: usize = lost().map(|g| g.at_once).sum();
        if at_once > 0 {
            phrases.push(p("over.atOnce", &[("n", at_once.to_string())]));
        }
    }
    let more = groups.iter().skip(GROUPS).map(|g| g.writes).sum();
    groups.truncate(GROUPS);
    Some(Over {
        writes,
        unread,
        keys,
        groups,
        more,
        basis: crate::depth::MEASURED,
        text: crate::phrase::en(&phrases),
        phrases,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(id: u64, at: i64, kind: &str, etag: &str) -> Record {
        let mut r = Record {
            id,
            kind: kind.into(),
            method: if kind == "GetObject" { "GET" } else { "PUT" }.into(),
            bucket: Some("b".into()),
            key: Some("log/a".into()),
            status: Some(200),
            latency_ms: 20.0,
            time: chrono::DateTime::from_timestamp_millis(1_700_000_000_000 + at).unwrap(),
            ..Default::default()
        };
        r.lists_mut().response_headers = vec![reqlog::Header::new("ETag", etag)];
        r
    }

    #[test]
    fn a_write_over_another_loses_what_was_never_read() {
        let rs = [
            rec(1, 0, "PutObject", "1"),
            // two at once
            rec(2, 10, "PutObject", "2"),
            rec(3, 100, "GetObject", "2"),
            rec(4, 200, "PutObject", "3"),
            rec(5, 300, "PutObject", "3"),
        ];
        let o = over(&rs).unwrap();
        assert_eq!((o.writes, o.unread, o.keys), (3, 1, 1));
        let was: Vec<(Was, usize)> = o.groups.iter().map(|g| (g.was, g.at_once)).collect();
        assert_eq!(was, [(Was::Unread, 1), (Was::Read, 0), (Was::Same, 0)]);
        assert!(over(&rs[..1]).is_none());
    }
}
