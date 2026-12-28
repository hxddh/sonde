//! What each of a run's outputs was made of: the version of each input read
//! before it was written, and whether that version still stood by then; and
//! what became of the output. Which reads a write was made of is not in the
//! requests: they are the reads the same process made since the same line
//! wrote last, or, where some of them name what the write does, those.
//! Said as modelled.

use sonde_proxy::callers::thread_of;
use std::collections::{BTreeMap, HashMap, HashSet};

use reqlog::Record;
use serde::Serialize;

use crate::phrase::{Phrase, p, plural};
use crate::profile::{end_us, object_of, start_us};
use crate::publish::writes_object;

/// The outputs told, and the inputs of each; the rest are counted.
const OUTPUTS: usize = 12;
const INPUTS: usize = 12;

/// What became of an output.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Fate {
    /// It stood when the run ended.
    Stands,
    /// Another write took its place, or a delete it, once it had been read.
    Used,
    /// ... and nothing had read it.
    Lost,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Input {
    /// `bucket/key`.
    pub key: String,
    /// Which of the run's writes of it was read, from 1; 0: one there
    /// before the run.
    pub version: usize,
    pub read_ms: f64,
    /// When another took its place, before the output was sent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stale_ms: Option<f64>,
    /// The request that read it.
    pub request: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Output {
    pub key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub place: Option<String>,
    /// The request that wrote it.
    pub request: u64,
    pub wrote_ms: f64,
    /// When it was gone; none where it stood to the end.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to_ms: Option<f64>,
    pub fate: Fate,
    /// Those gone stale first, then as they were read.
    pub inputs: Vec<Input>,
    #[serde(skip_serializing_if = "crate::retried::none")]
    pub more_inputs: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Lineage {
    /// Outputs made of something read, those of a stale input, and those
    /// gone unread.
    pub made: usize,
    pub stale: usize,
    pub lost: usize,
    pub to_ms: f64,
    /// Those wrong first.
    pub outputs: Vec<Output>,
    #[serde(skip_serializing_if = "crate::retried::none")]
    pub more: usize,
    pub basis: &'static str,
    pub phrases: Vec<Phrase>,
    pub text: String,
}

/// What changed objects, and the reads of those: by object, in time.
struct Changes {
    /// (object, when it was answered, its record)
    of: Vec<(u32, u32)>,
    reads: Vec<(u32, u32)>,
}

fn reads(r: &Record) -> bool {
    r.kind == "GetObject"
        && r.key.is_some()
        && !r.is_error()
        && r.status.is_some()
        && crate::episode::query(r, "versionId").is_none()
}

/// An object's hash, of its bucket and key.
fn hash(bucket: &str, key: &str) -> u32 {
    let r = Record {
        bucket: Some(bucket.into()),
        key: Some(key.into()),
        ..Default::default()
    };
    object_of(&r) as u32
}

impl Changes {
    fn of(records: &[Record], deleted: &[(usize, &str, &str)]) -> Changes {
        let mut of: Vec<(u32, u32)> = (records.iter().enumerate())
            .filter(|(_, r)| writes_object(r))
            .map(|(i, r)| (object_of(r) as u32, i as u32))
            .collect();
        of.extend(deleted.iter().map(|(i, b, k)| (hash(b, k), *i as u32)));
        let sort = |v: &mut Vec<(u32, u32)>| {
            v.sort_unstable_by_key(|(h, i)| (*h, end_us(&records[*i as usize]), *i));
        };
        sort(&mut of);
        let mut reads: Vec<(u32, u32)> = (records.iter().enumerate())
            .filter(|(_, r)| reads(r))
            .map(|(i, r)| (object_of(r) as u32, i as u32))
            .filter(|(h, _)| of.binary_search_by_key(h, |x| x.0).is_ok())
            .collect();
        sort(&mut reads);
        Changes { of, reads }
    }

    fn all<'v>(v: &'v [(u32, u32)], h: u32) -> &'v [(u32, u32)] {
        let from = v.partition_point(|x| x.0 < h);
        let to = v.partition_point(|x| x.0 <= h);
        &v[from..to]
    }

    /// The first change of `h` answered after `at`.
    fn next(&self, records: &[Record], h: u32, at: i64) -> Option<usize> {
        let of = Self::all(&self.of, h);
        let i = of.partition_point(|x| end_us(&records[x.1 as usize]) <= at);
        of.get(i).map(|x| x.1 as usize)
    }

    /// How many of its changes were answered by `at` that wrote it.
    fn version(&self, records: &[Record], h: u32, at: i64) -> usize {
        (Self::all(&self.of, h).iter())
            .map(|x| &records[x.1 as usize])
            .filter(|r| end_us(r) <= at && writes_object(r))
            .count()
    }

    /// When what `read` got was replaced, where that was before `by` was
    /// sent and not by who had read it to write it anew.
    fn replaced(
        &self,
        records: &[Record],
        read: u32,
        by: &Record,
        made_into: &HashMap<u32, u32>,
    ) -> Option<i64> {
        let x = &records[read as usize];
        let n = self.next(records, object_of(x) as u32, end_us(x))?;
        let then = &records[n];
        let own = made_into.get(&read) == Some(&(n as u32));
        // (a delete leaves what was read as true as it was)
        (writes_object(then) && !own && end_us(then) <= start_us(by)).then(|| end_us(then))
    }

    fn read(&self, records: &[Record], h: u32, from: i64, to: i64) -> bool {
        (Self::all(&self.reads, h).iter())
            .map(|x| &records[x.1 as usize])
            .any(|r| start_us(r) >= from && start_us(r) < to)
    }
}

/// What Python calls a file's own code: where its main thread begins.
const MODULE: &str = "<module>";

/// What of a key names it: its last part, without its endings.
fn stem(key: &str) -> &str {
    let name = key.rsplit('/').next().unwrap_or(key);
    name.split_once('.').map_or(name, |(s, _)| s)
}

/// None where nothing written was made of anything read.
pub(crate) fn lineage(
    records: &[Record],
    batches: &[(usize, Vec<reqlog::Deleted>)],
    start: i64,
) -> Option<Lineage> {
    let writes = |r: &Record| matches!(r.kind.as_str(), "PutObject" | "CompleteMultipartUpload");
    if !records.iter().any(|r| writes(r) && writes_object(r)) || !records.iter().any(reads) {
        return None;
    }
    let deleted = crate::publish::deleted(records, batches);
    let changes = Changes::of(records, &deleted);
    let gone: HashSet<usize> = deleted.iter().map(|(i, ..)| *i).collect();
    let ms = |us: i64| (us - start) as f64 / 1000.0;
    // the reads of each process in the order they were answered, and how far
    // each line that writes had got in them
    let mut read: HashMap<Option<u32>, Vec<u32>> = HashMap::new();
    let mut upto: BTreeMap<(Option<u32>, Option<String>), usize> = BTreeMap::new();
    let mut answered: Vec<u32> = (0..records.len() as u32)
        .filter(|i| reads(&records[*i as usize]))
        .collect();
    answered.sort_unstable_by_key(|i| end_us(&records[*i as usize]));
    let mut next = 0;
    let mut sent: Vec<u32> = (0..records.len() as u32)
        .filter(|i| {
            let r = &records[*i as usize];
            writes(r) && writes_object(r)
        })
        .collect();
    sent.sort_unstable_by_key(|i| start_us(&records[*i as usize]));
    let threads = (records.iter()).any(|r| thread_of(r).is_some_and(|f| f == MODULE));
    let (mut made, mut stale, mut lost) = (0, 0, 0);
    // the reads an object was written anew from, by the write
    let mut made_into: HashMap<u32, u32> = HashMap::new();
    let mut worst: Vec<((bool, bool), usize, Vec<u32>, usize)> = Vec::new();
    for w in sent {
        let w = w as usize;
        let r = &records[w];
        while let Some(i) = answered.get(next)
            && end_us(&records[*i as usize]) <= start_us(r)
        {
            let pid = sonde_proxy::callers::pid(&records[*i as usize]);
            read.entry(pid).or_default().push(*i);
            next += 1;
        }
        let pid = sonde_proxy::callers::pid(r);
        let Some(all) = read.get(&pid) else { continue };
        let at = upto
            .entry((pid, sonde_proxy::callers::caller(r)))
            .or_default();
        let since = &all[*at..];
        *at = all.len();
        if since.is_empty() {
            continue;
        }
        // (a thread that is no part of the main program writes what it read
        // itself: what the others read is nothing it was given to see)
        let thread = thread_of(r).filter(|f| *f != MODULE);
        let own: Vec<u32>;
        let since = match &thread {
            Some(f) if threads => {
                own = (since.iter().copied())
                    .filter(|i| thread_of(&records[*i as usize]).as_ref() == Some(f))
                    .collect();
                &own[..]
            }
            _ => since,
        };
        if since.is_empty() {
            continue;
        }
        let name = stem(r.key.as_deref().unwrap_or(""));
        let named: Vec<u32> = (since.iter().copied())
            .filter(|i| {
                name.len() > 2 && stem(records[*i as usize].key.as_deref().unwrap_or("")) == name
            })
            .collect();
        let of: &[u32] = if named.is_empty() { since } else { &named };
        let gone_by: HashSet<u32> = (of.iter().copied())
            .filter(|i| changes.replaced(records, *i, r, &made_into).is_some())
            .collect();
        let any = !gone_by.is_empty();
        let end = changes.next(records, object_of(r) as u32, end_us(r));
        // (a delete is meant: what is put away once it is of no more use is
        // not lost by it)
        let unread = end.is_some_and(|n| {
            !gone.contains(&n)
                && crate::run::content_of(&records[n]) != crate::run::content_of(r)
                && !changes.read(records, object_of(r) as u32, end_us(r), end_us(&records[n]))
        });
        // (what it read to write it anew is its own to go on with)
        for i in of {
            let x = &records[*i as usize];
            if (&x.bucket, &x.key) == (&r.bucket, &r.key) {
                made_into.insert(*i, w as u32);
            }
        }
        made += 1;
        stale += usize::from(any);
        lost += usize::from(unread);
        // (the wrong ones, then the first)
        let rank = (!any, !unread);
        if worst.len() == OUTPUTS && worst.last().is_some_and(|x| x.0 <= rank) {
            continue;
        }
        let mut few: Vec<u32> = of.to_vec();
        few.sort_by_key(|i| (!gone_by.contains(i), *i));
        few.truncate(INPUTS);
        let place = worst.partition_point(|x| x.0 <= rank);
        worst.insert(place, (rank, w, few, of.len()));
        worst.truncate(OUTPUTS);
    }
    if made == 0 {
        return None;
    }
    let name = |r: &Record| {
        format!(
            "{}/{}",
            r.bucket.as_deref().unwrap_or(""),
            r.key.as_deref().unwrap_or("")
        )
    };
    let outputs: Vec<Output> = (worst.into_iter())
        .map(|(rank, w, of, all)| {
            let r = &records[w];
            let h = object_of(r) as u32;
            let end = changes.next(records, h, end_us(r));
            let inputs: Vec<Input> = (of.iter())
                .map(|i| {
                    let x = &records[*i as usize];
                    let h = object_of(x) as u32;
                    let then = changes.replaced(records, *i, r, &made_into);
                    Input {
                        key: name(x),
                        version: changes.version(records, h, start_us(x)),
                        read_ms: ms(end_us(x)),
                        stale_ms: then.map(ms),
                        request: x.id,
                    }
                })
                .collect();
            Output {
                key: name(r),
                place: sonde_proxy::callers::edit_place(r),
                request: r.id,
                wrote_ms: ms(end_us(r)),
                to_ms: end.map(|n| ms(end_us(&records[n]))),
                fate: match (rank.1, end) {
                    (false, _) => Fate::Lost,
                    (true, Some(_)) => Fate::Used,
                    (true, None) => Fate::Stands,
                },
                more_inputs: all - inputs.len(),
                inputs,
            }
        })
        .collect();
    let mut phrases = vec![p(
        "lineage.made",
        &[
            ("n", made.to_string()),
            ("s", plural(made)),
            ("were", if made == 1 { "was" } else { "were" }.into()),
        ],
    )];
    if stale > 0 {
        phrases.push(p("lineage.stale", &[("n", stale.to_string())]));
    }
    if lost > 0 {
        phrases.push(p("lineage.lost", &[("n", lost.to_string())]));
    }
    if stale + lost == 0 {
        phrases.push(p("lineage.sound", &[]));
    }
    Some(Lineage {
        made,
        stale,
        lost,
        to_ms: records.iter().map(end_us).max().map_or(0.0, ms),
        more: made - outputs.len(),
        outputs,
        basis: "modelled",
        text: crate::phrase::en(&phrases),
        phrases,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(id: u64, kind: &str, key: &str, etag: &str) -> Record {
        let mut r = Record {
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
        let l = r.lists_mut();
        l.response_headers.push(reqlog::Header::new("etag", etag));
        // (a line for each folder)
        let line = key.len();
        let by = reqlog::Header::new("x-sonde-caller", format!("a.py:{line} f"));
        l.request_headers.push(by);
        r
    }

    #[test]
    fn what_another_thread_read_is_no_input_of_a_writer_of_its_own() {
        let of = |mut r: Record, way: &str| {
            let l = r.lists_mut();
            l.request_headers.retain(|h| h.name != "x-sonde-caller");
            let by = reqlog::Header::new("x-sonde-caller", way.split(" < ").next().unwrap());
            l.request_headers.push(by);
            let path = reqlog::Header::new(sonde_proxy::callers::PATH_HEADER, way);
            l.request_headers.push(path);
            r
        };
        let reader = "a.py:3 follow < a.py:9 <module>";
        let all = [
            of(asked(1, "GetObject", "in/a.csv", "1"), reader),
            of(asked(2, "PutObject", "in/b.csv", "2"), "a.py:5 shop"),
            of(asked(3, "PutObject", "total.json", "3"), reader),
        ];
        let l = told(&all).unwrap();
        assert_eq!(l.made, 1, "{l:?}");
        assert_eq!(l.outputs[0].key, "b/total.json");
    }

    fn told(records: &[Record]) -> Option<Lineage> {
        lineage(records, &[], start_us(&records[0]))
    }

    #[test]
    fn an_output_made_of_what_was_replaced_meanwhile_is_stale() {
        let mut other = asked(2, "PutObject", "in/a.csv", "2");
        // (written by another of the run's processes, which had read nothing)
        let by = reqlog::Header::new(sonde_proxy::callers::PID_HEADER, "7");
        other.lists_mut().request_headers.push(by);
        let all = [
            asked(1, "GetObject", "in/a.csv", "1"),
            other,
            asked(3, "PutObject", "out/a.json", "3"),
            asked(4, "GetObject", "in/b.csv", "4"),
            asked(5, "PutObject", "out/b.json", "5"),
        ];
        let l = told(&all).unwrap();
        assert_eq!((l.made, l.stale, l.lost), (2, 1, 0), "{l:?}");
        assert_eq!(l.outputs[0].key, "b/out/a.json");
        assert_eq!(l.outputs[0].inputs[0].stale_ms, Some(110.0));
        assert_eq!(l.outputs[0].inputs[0].version, 0);
        assert!(l.outputs[1].inputs.iter().all(|i| i.stale_ms.is_none()));
    }

    #[test]
    fn a_state_read_and_written_anew_makes_the_report_after_it_no_stale_one() {
        let l = told(&[
            asked(1, "GetObject", "state.json", "1"),
            asked(2, "PutObject", "state.json", "2"),
            asked(3, "PutObject", "report/a.json", "3"),
        ]);
        assert_eq!(l.unwrap().stale, 0);
    }

    #[test]
    fn an_output_written_over_unread_is_lost_and_one_read_or_the_same_is_not() {
        let of = |between: Option<Record>, etag: &str| {
            let mut all = vec![
                asked(1, "GetObject", "in/a.csv", "1"),
                asked(2, "PutObject", "out/a.json", "2"),
            ];
            all.extend(between);
            all.push(asked(5, "PutObject", "out/a.json", etag));
            told(&all).unwrap()
        };
        let l = of(None, "9");
        assert_eq!((l.lost, l.outputs[0].fate), (1, Fate::Lost));
        assert_eq!(of(None, "2").lost, 0);
        assert_eq!(
            of(Some(asked(3, "GetObject", "out/a.json", "2")), "9").lost,
            0
        );
    }

    #[test]
    fn a_run_that_reads_nothing_or_writes_nothing_has_no_lineage() {
        assert!(told(&[asked(1, "GetObject", "a", "1")]).is_none());
        assert!(told(&[asked(1, "PutObject", "a", "1")]).is_none());
    }
}
