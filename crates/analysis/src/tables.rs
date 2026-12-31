//! A run's tables: each version it committed, how long the files waited for
//! it, and what keeps two writers from committing over one another.
//!
//! A table's log names each commit once, and a store that takes a condition
//! refuses the second writer of a name. A commit sent with none is written
//! over by the next with nobody told: safe with one writer at a time only.
//! Said for each table once, and drawn on the order of publishing.

use std::collections::HashMap;

use reqlog::Record;
use serde::Serialize;

use crate::episode::{Tables, awaits, is_write};
use crate::phrase::{Phrase, p, plural};
use crate::profile::{end_us, start_us};
use crate::publish::writes_object;
use sonde_proxy::fault::condition_of;
use sonde_proxy::part::{Format, Part, part_of};

/// The tables told, and the commits of each: past these, neighbours are
/// drawn as one.
const TABLES: usize = 6;
const COMMITS: usize = 48;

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

#[derive(Default)]
struct Work<'a> {
    /// Files since the last commit: how many, the first's start, the last's end.
    files: usize,
    begun: usize,
    from: i64,
    wrote: i64,
    commits: Vec<Raw<'a>>,
    locked: bool,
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
    for r in writes {
        let (Some((format, root)), Some(bucket), Some(key)) =
            (of.table_of(r), r.bucket.as_deref(), r.key.as_deref())
        else {
            continue;
        };
        // (Hudi's metadata table is part of its table)
        let root = root.strip_suffix(".hoodie/metadata/").unwrap_or(root);
        let w = work.entry((format, bucket, root)).or_default();
        if key[root.len()..].starts_with(".hoodie/.locks/") && condition_of(r).is_some() {
            w.locked = true;
        }
        let part = of.part(r);
        // (an upload in parts is one write, there once it is completed)
        let whole = writes_object(r);
        match part.as_ref().and_then(version) {
            Some(_) if !whole => {}
            Some(version) => {
                let begun = start_us(r);
                w.commits.push(Raw {
                    r,
                    unnamed: version.is_none() && format == Format::Iceberg,
                    version,
                    files: w.files,
                    from: if w.files > 0 { w.from } else { begun },
                    wrote: if w.files > 0 {
                        w.wrote.min(begun)
                    } else {
                        begun
                    },
                });
                (w.files, w.begun) = (0, 0);
            }
            // (its rows: a manifest or a transaction is written at the commit)
            None if awaits(r, of)
                && part.as_ref().is_some_and(Part::is_content)
                && !key[root.len()..].starts_with(".hoodie/") =>
            {
                if w.begun == 0 {
                    (w.from, w.wrote) = (start_us(r), i64::MIN);
                }
                w.begun += 1;
                w.files += usize::from(whole);
                w.wrote = w.wrote.max(end_us(r));
            }
            None => {}
        }
    }
    let mut out: Vec<Table> = (work.into_iter())
        .filter_map(|(key, w)| table(key, w, start))
        .collect();
    out.sort_by(|a, b| (b.commits.cmp(&a.commits)).then_with(|| a.name.cmp(&b.name)));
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
    // two of them from the same files, a lock does)
    let held =
        |c: &Raw| w.locked || catalog(c) || (format != Format::Hudi && condition_of(c.r).is_some());
    let free: Vec<&Raw> = commits.iter().filter(|c| !held(c)).collect();
    let guard = if !free.is_empty() {
        Guard::None
    } else if w.locked {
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
            Guard::None if format == Format::Hudi => "table.unlocked",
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

/// As many as are drawn, and how many are not.
pub(crate) fn told(mut of: Vec<Table>) -> (Vec<Table>, usize) {
    let more = of.len().saturating_sub(TABLES);
    of.truncate(TABLES);
    (of, more)
}
