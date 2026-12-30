//! A finding as a picture: the few objects it is about, a row each, and what
//! was done to them over that stretch of the run, its own requests told from
//! the others'.

use std::collections::{BTreeMap, HashMap, HashSet};

use reqlog::Record;
use serde::{Deserialize, Serialize};

use crate::episode::query;
use crate::profile::{end_us, start_us};
use crate::publish::writes_object;

/// The rows drawn, and the requests on each.
const ROWS: usize = 6;
const MARKS: usize = 40;

/// What a request did to the object.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Did {
    Read,
    Looked,
    Listed,
    Wrote,
    Deleted,
    /// Refused, or never answered.
    Failed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Mark {
    pub request: u64,
    pub did: Did,
    pub from_ms: f64,
    pub to_ms: f64,
    /// One of the finding's own.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub own: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    /// `bucket/key`, or the folder a listing asked for (`bucket/prefix*`).
    pub on: String,
    pub marks: Vec<Mark>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Evidence {
    pub rows: Vec<Row>,
    /// The objects past those drawn.
    #[serde(default, skip_serializing_if = "crate::retried::none")]
    pub more: usize,
}

fn did(r: &Record) -> Did {
    if r.is_error() || r.status.is_none() {
        return Did::Failed;
    }
    match r.kind.as_str() {
        "HeadObject" => Did::Looked,
        k if k.starts_with("ListObject") => Did::Listed,
        k if k.starts_with("DeleteObject") => Did::Deleted,
        _ if writes_object(r) => Did::Wrote,
        _ => Did::Read,
    }
}

/// What the requests `own` were about. None where none names an object.
pub fn of(
    records: &[Record],
    batches: &[(usize, Vec<reqlog::Deleted>)],
    own: &HashSet<u64>,
    start: i64,
) -> Option<Evidence> {
    let mut on: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    let keys: HashMap<usize, &Vec<reqlog::Deleted>> =
        batches.iter().map(|(i, k)| (*i, k)).collect();
    let names = |i: usize, r: &Record| -> Vec<String> {
        let b = r.bucket.as_deref().unwrap_or("");
        if let Some(k) = r.key.as_deref() {
            return vec![format!("{b}/{k}")];
        }
        if let Some(batch) = keys.get(&i) {
            return batch.iter().map(|(k, _)| format!("{b}/{k}")).collect();
        }
        if r.kind.starts_with("ListObject") {
            return vec![format!("{b}/{}*", query(r, "prefix").unwrap_or(""))];
        }
        Vec::new()
    };
    let mut seen = 0;
    for (i, r) in records.iter().enumerate() {
        if own.contains(&r.id) {
            for n in names(i, r).into_iter().take(1000) {
                seen += 1;
                let e = on.entry(n).or_insert((0, seen));
                e.0 += 1;
            }
        }
    }
    // the objects most of its requests are about, as it came to them
    let mut few: Vec<(String, (usize, usize))> = on.into_iter().collect();
    let all = few.len();
    few.sort_by_key(|(_, (n, first))| (std::cmp::Reverse((*n).min(3)), *first));
    few.truncate(ROWS);
    few.sort_by_key(|(_, (_, first))| *first);
    if few.is_empty() {
        return None;
    }
    let at: HashMap<&str, usize> = few
        .iter()
        .enumerate()
        .map(|(i, x)| (x.0.as_str(), i))
        .collect();
    // (told by a hash first: a name is made for few of a million)
    let hashes: HashSet<u64> = (records.iter().enumerate())
        .filter(|(_, r)| own.contains(&r.id))
        .map(|(_, r)| crate::profile::object_of(r))
        .collect();
    let mut rows: Vec<Vec<Mark>> = vec![Vec::new(); few.len()];
    let ms = |us: i64| (us - start) as f64 / 1000.0;
    // (a key only a batch of its own names is in no request's hash)
    let batch = batches.iter().any(|(i, _)| own.contains(&records[*i].id));
    let near = |i: usize, r: &Record| {
        keys.contains_key(&i) || batch || hashes.contains(&crate::profile::object_of(r))
    };
    for (i, r) in records.iter().enumerate().filter(|(i, r)| near(*i, r)) {
        for n in names(i, r) {
            let Some(row) = at.get(n.as_str()) else {
                continue;
            };
            rows[*row].push(Mark {
                request: r.id,
                did: did(r),
                from_ms: ms(start_us(r)),
                to_ms: ms(end_us(r)),
                own: own.contains(&r.id),
                place: sonde_proxy::callers::edit_place(r),
            });
        }
    }
    for marks in &mut rows {
        if marks.len() > MARKS {
            // its own, then those nearest them in time
            marks.sort_by_key(|m| !m.own);
            marks.truncate(MARKS);
        }
        marks.sort_by(|a, b| a.from_ms.total_cmp(&b.from_ms));
    }
    Some(Evidence {
        more: all - few.len(),
        rows: (few.into_iter().zip(rows))
            .map(|((on, _), marks)| Row { on, marks })
            .collect(),
    })
}

/// Each fault among `observations` drawn, by the requests of its operations.
pub(crate) fn draw(
    observations: &mut [crate::episode::Observation],
    episodes: &[crate::episode::Episode],
    records: &[Record],
) {
    if observations.iter().all(|o| o.seen.is_none()) {
        return;
    }
    let batches = crate::detect::batch_deletes(records);
    let start = records.iter().map(start_us).min().unwrap_or(0);
    let draw = |o: &mut crate::episode::Observation| {
        let own: HashSet<u64> = (o.episodes.iter())
            .filter_map(|i| episodes.get(*i))
            .flat_map(|e| e.records.iter().copied())
            .collect();
        o.evidence = of(records, &batches, &own, start);
    };
    let draw = &draw;
    let each = observations.iter_mut().filter(|o| o.seen.is_some());
    crate::at_once::all(
        records.len(),
        each.map(|o| Box::new(move || draw(o)) as crate::at_once::Part)
            .collect(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_finding_is_drawn_by_its_objects_with_what_others_did_to_them() {
        let asked = |id: u64, kind: &str, key: &str| Record {
            id,
            time: chrono::DateTime::from_timestamp_millis(1_700_000_000_000 + 100 * id as i64)
                .unwrap(),
            kind: kind.into(),
            bucket: Some("b".into()),
            key: Some(key.into()),
            status: Some(200),
            latency_ms: 10.0,
            ..Default::default()
        };
        let all = [
            asked(1, "GetObject", "k"),
            asked(2, "PutObject", "k"),
            asked(3, "PutObject", "k"),
            asked(4, "GetObject", "other"),
        ];
        let e = of(&all, &[], &HashSet::from([1, 3]), start_us(&all[0])).unwrap();
        assert_eq!(e.rows.len(), 1);
        assert_eq!(e.rows[0].on, "b/k");
        let own: Vec<bool> = e.rows[0].marks.iter().map(|m| m.own).collect();
        assert_eq!(own, [true, false, true]);
        assert_eq!(e.rows[0].marks[1].did, Did::Wrote);
        assert!(of(&all, &[], &HashSet::new(), 0).is_none());
    }
}
