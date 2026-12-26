//! What became of each call that failed: sent again and answered, an answer
//! the program asked for (a condition not met), or never answered, and then
//! whether the program ended with an error or went on as if nothing were
//! missing.
//!
//! A call is all its attempts ([`crate::retried`]); one that failed is
//! answered too where the same was asked for again later, by other code.
//! How the program ended is its exit code, of a run sonde ran.

use std::collections::{BTreeMap, HashMap};

use reqlog::Record;
use serde::Serialize;

use crate::phrase::{Phrase, p, plural};
use crate::profile::{end_us, start_us};

/// The groups told; the calls of the rest are counted.
const GROUPS: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Fate {
    /// Not answered, and the program ended well all the same.
    WentOn,
    /// Not answered, and the program ended with an error.
    Stopped,
    /// Not answered; how the program ended is not known.
    Unknown,
    /// Sent or asked for again, and answered.
    Again,
    /// What it asked: a condition that was not met, a bucket there already.
    Told,
}

impl Fate {
    const ALL: [Fate; 5] = [
        Fate::WentOn,
        Fate::Stopped,
        Fate::Unknown,
        Fate::Again,
        Fate::Told,
    ];

    fn phrase(self) -> &'static str {
        match self {
            Fate::WentOn => "aftermath.wentOn",
            Fate::Stopped => "aftermath.stopped",
            Fate::Unknown => "aftermath.unknown",
            Fate::Again => "aftermath.again",
            Fate::Told => "aftermath.told",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Aftermath {
    /// The calls that failed.
    pub calls: usize,
    /// Those that went unanswered first, then by how many.
    pub groups: Vec<Group>,
    /// Calls of the groups past those.
    #[serde(skip_serializing_if = "crate::retried::none")]
    pub more: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    pub basis: &'static str,
    pub phrases: Vec<Phrase>,
    pub text: String,
}

/// The calls of one kind, from one line, that failed alike and came to the
/// same.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Group {
    pub kind: String,
    /// `503 SlowDown`, `500`, `no answer`: how its first attempt failed.
    pub failed: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub place: Option<String>,
    pub became: Fate,
    pub calls: usize,
    /// The attempts of them that failed.
    pub attempts: usize,
    /// Those a trial of sonde's failed.
    #[serde(skip_serializing_if = "crate::retried::none")]
    pub injected: usize,
    /// The first of them: its last attempt.
    pub first: u64,
}

fn asked(r: &Record) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let part = crate::episode::query(r, "partNumber");
    (r.kind.as_str(), r.bucket.as_deref(), r.key.as_deref(), part).hash(&mut h);
    h.finish()
}

/// Whether a failed answer is one the request asked for.
fn told(r: &Record) -> bool {
    let condition = || {
        let on = |h: &reqlog::Header| {
            h.name
                .get(..3)
                .is_some_and(|p| p.eq_ignore_ascii_case("if-"))
        };
        r.request_headers().iter().any(on)
    };
    match r.status {
        Some(412) => true,
        Some(409) => condition() || r.kind == "CreateBucket",
        _ => false,
    }
}

/// None where nothing failed.
pub(crate) fn aftermath(records: &[Record], exit: Option<i32>) -> Option<Aftermath> {
    let failed = |r: &Record| crate::summary::is_failure(r);
    // each call's attempts, by its last (a call of one attempt has none)
    let mut before: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut inner: std::collections::HashSet<usize> = Default::default();
    for mut chain in crate::retried::chains(records) {
        if let Some(last) = chain.pop() {
            inner.extend(&chain);
            before.insert(last, chain);
        }
    }
    let calls: Vec<usize> = (0..records.len())
        .filter(|i| !inner.contains(i) && (failed(&records[*i]) || before.contains_key(i)))
        .collect();
    if calls.is_empty() {
        return None;
    }
    // (when each of what went unanswered was last answered)
    let mut answered: HashMap<u64, i64> = (calls.iter())
        .filter(|i| failed(&records[**i]))
        .map(|i| (asked(&records[*i]), i64::MIN))
        .collect();
    if !answered.is_empty() {
        for r in records.iter().filter(|r| !r.is_error()) {
            if let Some(at) = answered.get_mut(&asked(r)) {
                *at = (*at).max(start_us(r));
            }
        }
    }
    let mut groups: BTreeMap<(Fate, String, String, Option<String>), Group> = BTreeMap::new();
    for i in calls.iter().copied() {
        let r = &records[i];
        let earlier = before.get(&i).map_or(&[][..], |x| x);
        let first = earlier.first().map_or(r, |f| &records[*f]);
        let became = if !failed(r) || answered[&asked(r)] >= end_us(r) {
            Fate::Again
        } else if told(r) {
            Fate::Told
        } else {
            match exit {
                Some(0) => Fate::WentOn,
                Some(_) => Fate::Stopped,
                None => Fate::Unknown,
            }
        };
        let (how, place) = (
            crate::retried::failed_as(first),
            sonde_proxy::callers::edit_place(r),
        );
        let key = (became, r.kind.to_string(), how.clone(), place.clone());
        let g = groups.entry(key).or_insert_with(|| Group {
            kind: r.kind.to_string(),
            failed: how,
            place,
            became,
            calls: 0,
            attempts: 0,
            injected: 0,
            first: r.id,
        });
        g.calls += 1;
        g.attempts += earlier.len() + usize::from(failed(r));
        g.injected += usize::from(first.rare().injected.is_some());
    }
    let mut groups: Vec<Group> = groups.into_values().collect();
    let open = |f: Fate| matches!(f, Fate::WentOn | Fate::Stopped | Fate::Unknown);
    groups.sort_by_key(|g| (!open(g.became), std::cmp::Reverse(g.calls), g.first));
    let count = |f: Fate| -> usize {
        let of = groups.iter().filter(|g| g.became == f);
        of.map(|g| g.calls).sum()
    };
    let mut phrases = vec![p(
        "aftermath.failed",
        &[("n", calls.len().to_string()), ("s", plural(calls.len()))],
    )];
    let parts = Fate::ALL.map(|f| (f, count(f)));
    for (k, (f, n)) in parts.iter().filter(|x| x.1 > 0).enumerate() {
        phrases.push(p(
            if k > 0 {
                "aftermath.then"
            } else {
                "aftermath.colon"
            },
            &[],
        ));
        phrases.push(p(
            f.phrase(),
            &[
                ("n", n.to_string()),
                ("s", plural(*n)),
                ("were", if *n == 1 { "was" } else { "were" }.into()),
                ("code", exit.unwrap_or(0).to_string()),
            ],
        ));
    }
    let more = groups.iter().skip(GROUPS).map(|g| g.calls).sum();
    groups.truncate(GROUPS);
    Some(Aftermath {
        calls: calls.len(),
        groups,
        more,
        exit_code: exit,
        basis: crate::depth::MEASURED,
        text: crate::phrase::en(&phrases),
        phrases,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(id: u64, at: i64, kind: &str, key: &str, status: u16) -> Record {
        Record {
            id,
            kind: kind.into(),
            method: if kind == "GetObject" { "GET" } else { "PUT" }.into(),
            bucket: Some("b".into()),
            key: Some(key.into()),
            status: Some(status),
            latency_ms: 5.0,
            time: chrono::DateTime::from_timestamp_millis(1_700_000_000_000 + at).unwrap(),
            ..Default::default()
        }
    }

    fn fates(rs: &[Record], exit: Option<i32>) -> Vec<(Fate, usize)> {
        let a = aftermath(rs, exit).unwrap();
        a.groups.iter().map(|g| (g.became, g.calls)).collect()
    }

    #[test]
    fn a_failure_is_answered_later_or_the_program_says_how_it_ended() {
        let rs = [
            rec(1, 0, "GetObject", "a", 403),
            rec(2, 100, "GetObject", "b", 500),
            rec(3, 9000, "GetObject", "b", 200),
            rec(4, 9100, "PutObject", "c", 412),
        ];
        use Fate::*;
        assert_eq!(fates(&rs, Some(0)), [(WentOn, 1), (Again, 1), (Told, 1)]);
        assert_eq!(fates(&rs, Some(1))[0], (Stopped, 1));
        assert_eq!(fates(&rs, None)[0], (Unknown, 1));
        let a = aftermath(&rs, Some(0)).unwrap();
        assert_eq!(
            a.text,
            "3 calls failed: 1 was never answered, and the program went on and ended with exit code 0; 1 was sent again and answered; 1 was the answer to a condition"
        );
        // nothing failed: a key that is not there is an answer
        assert!(aftermath(&[rec(1, 0, "GetObject", "a", 404)], Some(0)).is_none());
    }
}
