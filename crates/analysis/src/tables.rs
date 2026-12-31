//! A run's tables: each version it committed, how long the files waited for
//! it, and what keeps two writers from committing over one another.
//!
//! A table's log names each commit once, and a store that takes a condition
//! refuses the second writer of a name. A commit sent with none is written
//! over by the next with nobody told: safe with one writer at a time only.
//! Said for each table once, and drawn on the order of publishing.

use std::collections::{HashMap, HashSet};

use reqlog::Record;
use serde::Serialize;

use crate::episode::{Tables, awaits, instant_of, is_write};
use crate::phrase::{Phrase, p, plural};
use crate::profile::{end_us, start_us};
use crate::publish::writes_object;
use sonde_proxy::fault::condition_of;
use sonde_proxy::part::{Format, Part, part_of};

/// The tables told, and the commits of each: past these, neighbours are
/// drawn as one.
const TABLES: usize = 6;
const COMMITS: usize = 24;
/// Where Hudi keeps its locks, under the table's root.
const LOCKS: &str = ".hoodie/.locks/";

/// What keeps two writers of a table apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Guard {
    /// Every commit was sent with one: the store refuses the second writer.
    Condition,
    /// A lock kept in the table's own folder, taken with a condition.
    Lock,
    /// The commit is a catalog's, not the store's.
    Catalog,
    /// Some or all were sent with nothing.
    None,
}

/// A version committed, or several neighbours together (`n`).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Commit {
    /// As the table's log names it. Absent where it names none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    pub n: usize,
    /// The commit's request (the last of several).
    pub at: u64,
    pub files: usize,
    /// The first of its files begun and the last one there (the commit's
    /// own time when it brought none), then the commit sent and answered.
    pub from_ms: f64,
    pub wrote_ms: f64,
    pub sent_ms: f64,
    pub to_ms: f64,
    pub held: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Table {
    pub format: Format,
    /// `bucket/folder`.
    pub name: String,
    pub guard: Guard,
    /// How many commits, and those sent with no condition.
    pub commits: usize,
    pub free: usize,
    /// The longest its files waited for their commit, from the last one's
    /// answer. Absent when no commit brought files.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub waited_ms: Option<f64>,
    /// The line of the first commit that rests on one writer.
    #[serde(skip)]
    pub place: Option<String>,
    #[serde(skip)]
    pub first_free: Option<u64>,
    pub versions: Vec<Commit>,
    pub phrases: Vec<Phrase>,
    pub text: String,
}

struct Raw<'a> {
    r: &'a Record,
    version: Option<String>,
    /// An Iceberg file with no version in its name: a commit in a table
    /// where none has one, else a file on its way to be renamed.
    unnamed: bool,
    files: usize,
    from: i64,
    wrote: i64,
}

/// Files no commit took yet: how many, the first's start, the last's end.
#[derive(Clone, Copy)]
struct Pending {
    files: usize,
    from: i64,
    wrote: i64,
}

impl Pending {
    fn with(self, o: Self) -> Self {
        Self {
            files: self.files + o.files,
            from: self.from.min(o.from),
            wrote: self.wrote.max(o.wrote),
        }
    }
}

#[derive(Default)]
struct Work<'a> {
    /// The next commit's files, and those of a Hudi instant by its name:
    /// two writers' are there at once.
    next: Option<Pending>,
    of: HashMap<&'a str, Pending>,
    /// The Hudi instants completed.
    done: HashSet<String>,
    commits: Vec<Raw<'a>>,
    /// When a lock in the table's folder was held.
    locks: Vec<(i64, i64)>,
}

/// When a Hudi lock's file was held, from its own requests in order. It is
/// taken by a conditional write after a read of it (or of a name not there),
/// renewed by others with no read between, and let go by the last of these,
/// or by a delete. (Hudi 1.2's `StorageBasedLockProvider`: letting go writes
/// the file again, said to have expired; its content is not recorded.)
fn held_spans(of: &[&Record]) -> Vec<(i64, i64)> {
    let mut out = Vec::new();
    // (taken at, the last write begun, how many)
    let mut now: Option<(i64, i64, usize)> = None;
    let mut read = false;
    for r in of {
        let at = start_us(r);
        if r.method == "DELETE" {
            if !r.is_error() {
                out.extend(now.take().map(|(from, ..)| (from, at)));
            }
            read = false;
        } else if !is_write(r) {
            read = true;
        } else if !r.is_error() && condition_of(r).is_some() {
            match &mut now {
                Some((_, last, n)) if !read => (*last, *n) = (at, n.saturating_add(1)),
                _ => {
                    // (one never seen let go: held until another took it, whose
                    // read may have been a second writer's wait)
                    out.extend(now.map(|(from, last, n)| (from, if n > 1 { last } else { at })));
                    now = Some((end_us(r), at, 1));
                }
            }
            read = false;
        }
    }
    out.extend(now.map(|(from, last, n)| (from, if n > 1 { last } else { i64::MAX })));
    out
}

/// The version a commit's part names, when it is one a writer races for:
/// None for a file, a hint, a table's metadata table.
fn version(part: &Part) -> Option<Option<String>> {
    Some(match part {
        Part::SlateManifest(n) => Some(format!("manifest {n}")),
        Part::SlateWal(n) => Some(format!("WAL {n}")),
        Part::IcebergMetadata(v) => v.map(|v| format!("v{v}")),
        Part::DeltaCommit(n) | Part::DeltaStagedCommit(n) | Part::LanceManifest(n) => {
            Some(n.to_string())
        }
        Part::PaimonSnapshot(n) => Some(n.to_string()),
        Part::HudiInstant {
            instant,
            metadata: false,
            ..
        } if part.names_files() => Some(instant.clone()),
        Part::IcechunkRepo | Part::IcechunkRef => None,
        _ => return None,
    })
}

/// A table by its format, its bucket and its root.
type Key<'a> = (Format, &'a str, &'a str);

/// The tables a run committed to, the most commits first.
pub(crate) fn tables(records: &[Record], of: &Tables, start: i64) -> Vec<Table> {
    let mut writes: Vec<&Record> = (records.iter())
        .filter(|r| is_write(r) && !r.is_error() && r.method != "DELETE")
        .collect();
    writes.sort_unstable_by_key(|r| (start_us(r), r.id));
    let mut work: HashMap<Key, Work> = HashMap::new();
    // (a lock's file is no part of the table's log: `h/.hoodie/.locks/table_lock.json`)
    let lock = |r: &Record| (r.key.as_deref()).is_some_and(|k| k.contains(LOCKS));
    let mut locks: HashMap<(&str, &str), Vec<&Record>> = HashMap::new();
    for r in records.iter().filter(|r| lock(r)) {
        if let (Some(b), Some(k)) = (r.bucket.as_deref(), r.key.as_deref()) {
            locks.entry((b, k)).or_default().push(r);
        }
    }
    for r in writes {
        if lock(r) {
            continue;
        }
        let (Some((format, root)), Some(bucket), Some(key)) =
            (of.table_of(r), r.bucket.as_deref(), r.key.as_deref())
        else {
            continue;
        };
        // (Hudi's metadata table is part of its table)
        let root = root.strip_suffix(".hoodie/metadata/").unwrap_or(root);
        let w = work.entry((format, bucket, root)).or_default();
        let part = of.part(r);
        // (an upload in parts is one write, there once it is completed)
        let whole = writes_object(r);
        match part.as_ref().and_then(version) {
            Some(_) if !whole => {}
            Some(version) => {
                let begun = start_us(r);
                let mut took = w.next.take();
                if format == Format::Hudi
                    && let Some(i) = &version
                {
                    let own = w.of.remove(i.as_str());
                    took = match (took, own) {
                        (Some(a), Some(b)) => Some(a.with(b)),
                        (a, b) => a.or(b),
                    };
                    w.done.insert(i.clone());
                }
                let took = took.filter(|p| p.files > 0);
                w.commits.push(Raw {
                    r,
                    unnamed: version.is_none() && format == Format::Iceberg,
                    version,
                    files: took.map_or(0, |p| p.files),
                    from: took.map_or(begun, |p| p.from),
                    wrote: took.map_or(begun, |p| p.wrote.min(begun)),
                });
            }
            // (its rows: a manifest or a transaction is written at the commit)
            None if awaits(r, of)
                && part.as_ref().is_some_and(Part::is_content)
                && !key[root.len()..].starts_with(".hoodie/") =>
            {
                let file = Pending {
                    files: usize::from(whole),
                    from: start_us(r),
                    wrote: end_us(r),
                };
                // (an older Hudi's log file has its base's instant, long done)
                match instant_of(key).filter(|(i, _)| !w.done.contains(*i)) {
                    Some((i, _)) => {
                        w.of.entry(i)
                            .and_modify(|p| *p = p.with(file))
                            .or_insert(file);
                    }
                    None => w.next = Some(w.next.map_or(file, |p| p.with(file))),
                }
            }
            None => {}
        }
    }
    let mut out: Vec<Table> = (work.into_iter())
        .filter_map(|(key, mut w)| {
            if key.0 == Format::Hudi {
                for ((b, k), of) in &mut locks {
                    if *b == key.1 && k.split_once(LOCKS).is_some_and(|(root, _)| root == key.2) {
                        of.sort_by_key(|r| (start_us(r), r.id));
                        w.locks.extend(held_spans(of));
                    }
                }
            }
            table(key, w, start)
        })
        .collect();
    out.sort_by(|a, b| {
        (b.commits.cmp(&a.commits))
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| a.format.name().cmp(b.format.name()))
    });
    out
}

/// Whether an Iceberg metadata file is one a Hadoop catalog commits
/// (`v3.metadata.json`): the others' names are no one else's, and the
/// commit is the catalog's.
fn hadoop(r: &Record) -> bool {
    let name = (r.key.as_deref().unwrap_or("").rsplit('/').next()).unwrap_or("");
    name.starts_with('v') && name.as_bytes().get(1).is_some_and(u8::is_ascii_digit)
}

fn table((format, bucket, root): Key, w: Work, start: i64) -> Option<Table> {
    let mut commits = w.commits;
    if commits.iter().any(|c| !c.unnamed) {
        // (written under another name first: its files are the commit's)
        let mut held: Option<(usize, i64, i64)> = None;
        commits.retain_mut(|c| {
            if c.unnamed {
                let (n, from) = held.map_or((0, c.from), |(n, from, _)| (n, from));
                held = Some((n + c.files, from, c.wrote));
                return false;
            }
            if let Some((n, from, wrote)) = held.take()
                && n > 0
            {
                (c.files, c.from, c.wrote) = (c.files + n, from, c.wrote.min(wrote));
            }
            true
        });
    }
    if commits.is_empty() {
        return None;
    }
    let catalog = |c: &Raw| match c.r.key.as_deref().and_then(part_of) {
        Some(Part::DeltaStagedCommit(_)) => true,
        Some(Part::IcebergMetadata(_)) => !hadoop(c.r),
        _ => false,
    };
    // (a Hudi writer's instants are its own: no condition on their names keeps
    // two of them from the same files, a lock held meanwhile does)
    let locked =
        |c: &Raw| (w.locks.iter()).any(|(from, to)| *from <= start_us(c.r) && end_us(c.r) <= *to);
    let held = |c: &Raw| {
        locked(c) || catalog(c) || (format != Format::Hudi && condition_of(c.r).is_some())
    };
    let free: Vec<&Raw> = commits.iter().filter(|c| !held(c)).collect();
    let guard = if !free.is_empty() {
        Guard::None
    } else if format == Format::Hudi {
        Guard::Lock
    } else if commits.iter().any(catalog) {
        Guard::Catalog
    } else {
        Guard::Condition
    };
    let waited = (commits.iter().filter(|c| c.files > 0))
        .map(|c| (start_us(c.r) - c.wrote).max(0))
        .max();
    let name = format!("{bucket}/{}", root.trim_end_matches('/'));
    let (n, m) = (commits.len(), free.len());
    let args = [
        ("key", name.clone()),
        ("format", format.name().to_string()),
        ("n", n.to_string()),
        ("s", plural(n)),
        ("m", m.to_string()),
    ];
    let phrases = vec![p(
        match guard {
            Guard::Condition => "table.condition",
            Guard::Lock => "table.lock",
            Guard::Catalog => "table.catalog",
            Guard::None if format == Format::Hudi && m == n => "table.unlocked",
            Guard::None if format == Format::Hudi => "table.unlocked.some",
            Guard::None if m == n => "table.free",
            Guard::None => "table.free.some",
        },
        &args,
    )];
    let ms = |us: i64| ((us - start) as f64 / 100.0).round() / 10.0;
    let versions = (commits.chunks(n.div_ceil(COMMITS)))
        .map(|of| {
            let (first, last) = (&of[0], &of[of.len() - 1]);
            // (of several, the first's files and the last's commit)
            Commit {
                version: last.version.clone(),
                n: of.len(),
                at: last.r.id,
                files: of.iter().map(|c| c.files).sum(),
                from_ms: ms(first.from),
                wrote_ms: ms(first.wrote),
                sent_ms: ms(start_us(first.r)),
                to_ms: ms(of.iter().map(|c| end_us(c.r)).max().unwrap_or(start)),
                held: of.iter().all(held),
            }
        })
        .collect();
    Some(Table {
        format,
        name,
        guard,
        commits: n,
        free: m,
        waited_ms: waited.map(|us| us as f64 / 1000.0),
        place: (free.first()).and_then(|c| sonde_proxy::callers::edit_place(c.r)),
        first_free: free.first().map(|c| c.r.id),
        versions,
        text: crate::phrase::en(&phrases),
        phrases,
    })
}

/// Those drawn, and the rest.
pub(crate) fn told(mut of: Vec<Table>) -> (Vec<Table>, Vec<Table>) {
    let rest = of.split_off(TABLES.min(of.len()));
    (of, rest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::DateTime;

    /// A write of `bytes` that took `ms`, with a condition when `held`.
    fn put(id: u64, at_ms: i64, ms: f64, key: &str, held: bool) -> Record {
        let mut r = Record {
            id,
            time: DateTime::from_timestamp_millis(1_700_000_000_000 + at_ms).unwrap(),
            method: "PUT".into(),
            kind: "PutObject".into(),
            bucket: Some("b".into()),
            key: Some(key.into()),
            status: Some(200),
            latency_ms: ms,
            ..Default::default()
        };
        if held {
            (r.lists_mut().request_headers).push(reqlog::Header::new("If-None-Match", "*"));
        }
        r
    }

    fn of(rs: &[Record]) -> Vec<Table> {
        let refs: Vec<&Record> = rs.iter().collect();
        tables(rs, &Tables::of(&refs), start_us(&rs[0]))
    }

    /// A Delta table of three commits, each a file and its commit.
    fn delta(held: [bool; 3]) -> Vec<Record> {
        (0..3u64)
            .flat_map(|n| {
                let at = n as i64 * 1_000;
                let file = format!(
                    "d/part-0000{n}-3b9f0b3e-6d57-4a7e-9d2c-5b7a1c2d3e4f-c000.snappy.parquet"
                );
                [
                    put(n * 2 + 1, at, 100.0, &file, false),
                    put(
                        n * 2 + 2,
                        at + 400,
                        50.0,
                        &format!("d/_delta_log/{n:020}.json"),
                        held[n as usize],
                    ),
                ]
            })
            .collect()
    }

    #[test]
    fn a_table_says_what_keeps_its_writers_apart() {
        let t = &of(&delta([true; 3]))[0];
        assert_eq!((t.guard, t.commits, t.free), (Guard::Condition, 3, 0));
        assert_eq!(t.name, "b/d");
        assert!(t.text.starts_with("several writers are safe"), "{}", t.text);

        let t = &of(&delta([true, false, true]))[0];
        assert_eq!((t.guard, t.free, t.first_free), (Guard::None, 1, Some(4)));
        let t = &of(&delta([false; 3]))[0];
        assert!(t.text.starts_with("one writer at a time"), "{}", t.text);

        // Iceberg: a Hadoop catalog's names are raced for, another's are not
        let ice = |name: &str| {
            of(&[put(
                1,
                0,
                5.0,
                &format!("i/metadata/{name}.metadata.json"),
                false,
            )])
        };
        assert_eq!(ice("v2")[0].guard, Guard::None);
        assert_eq!(
            ice("00001-9a94cb5a-6cfb-4fa6-8e1d-46120689d90d")[0].guard,
            Guard::Catalog
        );

        // Hudi: the lock in the table, not a condition on an instant
        let instant = put(
            9,
            900,
            5.0,
            "h/.hoodie/timeline/20261231070815116_20261231070827942.commit",
            false,
        );
        assert_eq!(of(std::slice::from_ref(&instant))[0].guard, Guard::None);
        let lock = |id, at| put(id, at, 5.0, "h/.hoodie/.locks/table_lock.json", true);
        let look = |id, at| Record {
            method: "GET".into(),
            kind: "GetObject".into(),
            ..lock(id, at)
        };
        assert_eq!(
            of(&[lock(1, 0), instant.clone()])[0].guard,
            Guard::Lock,
            "never let go"
        );
        // taken, renewed, let go: held between, and not before nor after, though it is taken again
        let taken = |a: i64, b: i64| {
            of(&[
                look(1, a - 20),
                lock(2, a),
                lock(3, i64::midpoint(a, b)),
                lock(4, b),
                instant.clone(),
                look(10, 5000),
                lock(11, 5010),
                lock(12, 5050),
            ])
            .remove(0)
        };
        assert_eq!(taken(100, 2000).guard, Guard::Lock);
        assert_eq!(taken(100, 800).guard, Guard::None, "let go before");
        assert_eq!(taken(1000, 2000).guard, Guard::None, "taken after");
        // a second writer that looks while it waits lets go of nothing
        let waited = [lock(1, 0), look(2, 500), instant.clone(), lock(3, 1500)];
        assert_eq!(of(&waited)[0].guard, Guard::Lock);
        // one of two commits under it
        let later = Record {
            key: Some("h/.hoodie/timeline/20261231070915116_20261231070927942.commit".into()),
            ..put(20, 6000, 5.0, "", false)
        };
        let t = &of(&[lock(1, 0), lock(2, 2000), instant, later])[0];
        assert_eq!((t.guard, t.commits, t.free), (Guard::None, 2, 1));
        assert!(t.text.contains("1 of 2 commits"), "{}", t.text);
    }

    #[test]
    fn a_table_past_those_drawn_still_rests_on_one_writer() {
        let commit = |id: u64, table: usize, n: u64, held| {
            let key = format!("t{table}/_delta_log/{n:020}.json");
            put(id, id as i64 * 10, 5.0, &key, held)
        };
        let mut rs: Vec<Record> = (0..14)
            .map(|i| commit(i + 1, i as usize / 2, i % 2, true))
            .collect();
        rs.push(commit(15, 9, 0, false));
        let start = start_us(&rs[0]);
        let of = crate::publish::publishing(&rs, start, true).unwrap();
        assert_eq!((of.tables.len(), of.more_tables), (TABLES, 2));
        assert!(of.text.contains("15 commits to 8 tables"), "{}", of.text);
        let every: Vec<&Table> = of.tables.iter().chain(&of.undrawn).collect();
        let rests = crate::premises::premises(&rs, Vec::new(), &[], &every, start).unwrap();
        assert_eq!(rests.premises[0].key, "b/t9");
    }

    #[test]
    fn two_hudi_writers_files_are_each_their_own_commits() {
        let (a, b) = ("20261112093000123", "20261112093000456");
        let base = |id, at, i: &str| {
            put(
                id,
                at,
                100.0,
                &format!("h/p/{id}a-0_0-1-2_{i}.parquet"),
                false,
            )
        };
        let log = |id, at, i: &str| {
            put(
                id,
                at,
                100.0,
                &format!("h/p/.{id}a-0_{i}.log.1_0-1-2"),
                false,
            )
        };
        let done = |id, at, i: &str| put(id, at, 5.0, &format!("h/.hoodie/{i}.commit"), false);
        let rs = [
            base(1, 0, a),
            base(2, 500, b),
            log(3, 600, b),
            done(4, 1000, a),
            // an older Hudi's log file, by its base's instant: the next commit's
            log(5, 2000, a),
            done(6, 3000, b),
        ];
        let t = of(&rs).remove(0);
        let said: Vec<_> = (t.versions.iter())
            .map(|v| {
                (
                    v.version.as_deref().unwrap(),
                    v.files,
                    v.from_ms,
                    v.wrote_ms,
                )
            })
            .collect();
        assert_eq!(said, [(a, 1, 0.0, 100.0), (b, 3, 500.0, 2100.0)]);
        // one whose commit never came is no other's
        let t = of(&rs[..4]).remove(0);
        assert_eq!((t.versions.len(), t.versions[0].files), (1, 1));
    }

    #[test]
    fn a_version_holds_its_files_and_how_long_they_waited() {
        let t = &of(&delta([true; 3]))[0];
        assert_eq!(t.waited_ms, Some(300.0));
        let v = &t.versions[1];
        assert_eq!((v.version.as_deref(), v.files, v.at), (Some("1"), 1, 4));
        assert_eq!(
            (v.from_ms, v.wrote_ms, v.sent_ms, v.to_ms),
            (1000.0, 1100.0, 1400.0, 1450.0)
        );

        // (a file renamed into its version is that version's)
        let t = &of(&[
            put(
                1,
                0,
                10.0,
                "i/data/00000-0-9a94cb5a-6cfb-4fa6-8e1d-46120689d90d-0-00001.parquet",
                false,
            ),
            put(
                2,
                50,
                5.0,
                "i/metadata/9a94cb5a-6cfb-4fa6-8e1d-46120689d90d.metadata.json",
                false,
            ),
            put(3, 60, 5.0, "i/metadata/v2.metadata.json", false),
        ])[0];
        assert_eq!((t.commits, t.versions[0].files), (1, 1));

        // past what is drawn, neighbours are one, and none is lost
        let many: Vec<Record> = (0..100u64)
            .map(|n| {
                put(
                    n + 1,
                    n as i64 * 10,
                    5.0,
                    &format!("d/_delta_log/{n:020}.json"),
                    true,
                )
            })
            .collect();
        let t = &of(&many)[0];
        assert!(t.versions.len() <= COMMITS);
        assert_eq!(t.versions.iter().map(|v| v.n).sum::<usize>(), 100);
    }
}
