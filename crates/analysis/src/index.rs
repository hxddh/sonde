//! One index per runs folder (`.index.jsonl`): all that sonde keeps beside
//! the runs in it, in one file under one lock. Of each run: its counts and
//! figures ([`crate::summary`]), its trials' verdicts ([`crate::trial`]),
//! the exit code its program ended with, the title it was given. Of the
//! folder: each program's baseline, findings ([`crate::fixloop`]) and trial
//! history, the files imported into it, and where each import of logs got to.
//!
//! The index is a log: each change is a line appended (under a lock, so the
//! app and the CLI may write at once), and the last line about a thing is
//! what holds. A change that changes nothing is not written, and when most of
//! the file is stale it is written again, compacted.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::summary::Counted;
use crate::trial::Trial;

/// The index's name in a runs folder: hidden, so that a listing of the
/// folder is its runs.
pub const FILE: &str = ".index.jsonl";

/// What the index keeps of one run.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub counted: Option<Counted>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trials: Option<Vec<Trial>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit: Option<i32>,
    /// The title it was given (in the app).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// A replay's: what the program relies on, and how the store answered
    /// (`probes::relies::Relied`, each).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relies: Option<Value>,
    /// A replay's: what of the run it tried ([`crate::tried::Tried`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tried: Option<Value>,
    /// What an agent said of the run, held to it ([`crate::review::Review`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<Value>,
    /// How long the program took run once more to confirm what its time
    /// said ([`crate::fixloop::on_time_alone`]), in ms, as runs are compared.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub again_ms: Option<f64>,
}

/// What the index keeps of the folder, each by its key.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Folder {
    /// Program → the name of its baseline run.
    pub baselines: BTreeMap<String, String>,
    /// Program → its findings across its runs ([`crate::fixloop::Program`]).
    pub findings: BTreeMap<String, Value>,
    /// Program → scenario → its verdicts ([`crate::trial::Verdicts`]).
    pub verdicts: BTreeMap<String, Value>,
    /// A file's digest → the run it was imported as (the app's).
    pub imports: BTreeMap<String, String>,
    /// A log source → where its last import got to.
    pub marks: BTreeMap<String, Value>,
    /// Runs written elsewhere (`-o`), by their whole path: listed with the
    /// folder's own ([`note_elsewhere`]).
    pub elsewhere: std::collections::BTreeSet<String>,
    /// Runs this sonde recorded elsewhere (`-o`), by their whole path → the
    /// SHA-256 of the file it wrote ([`note_recorded`]): what makes such a
    /// run [`recorded_in`] while the file there is still that one.
    pub recorded: BTreeMap<String, String>,
}

/// One line of the index: a change to one run's entry (by its file name),
/// or to one of the folder's keeps (by its key).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "set", content = "value")]
pub enum Change {
    Counted(Box<Counted>),
    Trials(Vec<Trial>),
    Exit(i32),
    NoCounted,
    NoTrials,
    /// A run's title; none: no title.
    Title(Option<String>),
    /// A replay's reliances and their verdicts.
    Relies(Value),
    Tried(Value),
    /// What an agent said of the run, held to it (50.0).
    Review(Value),
    /// The time of the run made again to confirm this one's.
    Again(f64),
    /// The run is gone: nothing of it is kept.
    Gone,
    /// A program's baseline run; none: no baseline.
    Baseline(Option<String>),
    /// A program's findings; none: forgotten.
    Findings(Option<Value>),
    /// A program's verdicts; none: forgotten.
    Verdicts(Option<Value>),
    /// The run a file was imported as; none: forgotten.
    Import(Option<String>),
    /// Where a log source's imports got to.
    Mark(Option<Value>),
    /// A run written elsewhere, by its whole path: listed here (true) or
    /// no longer (false).
    Elsewhere(bool),
    /// A run this sonde recorded elsewhere, by its whole path: the SHA-256
    /// of the file it wrote; none: forgotten.
    Recorded(Option<String>),
}

#[derive(Serialize, Deserialize)]
struct Line {
    name: String,
    #[serde(flatten)]
    change: Change,
}

/// Everything an index holds: its runs' entries and the folder's keeps.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Index {
    pub runs: BTreeMap<String, Entry>,
    pub folder: Folder,
}

fn keep<T>(map: &mut BTreeMap<String, T>, name: &str, v: Option<T>) {
    match v {
        Some(v) => {
            map.insert(name.to_string(), v);
        }
        None => {
            map.remove(name);
        }
    }
}

fn apply(index: &mut Index, name: &str, change: Change) {
    let f = &mut index.folder;
    match change {
        Change::Baseline(v) => return keep(&mut f.baselines, name, v),
        Change::Findings(v) => return keep(&mut f.findings, name, v),
        Change::Verdicts(v) => return keep(&mut f.verdicts, name, v),
        Change::Import(v) => return keep(&mut f.imports, name, v),
        Change::Mark(v) => return keep(&mut f.marks, name, v),
        Change::Recorded(v) => return keep(&mut f.recorded, name, v),
        Change::Elsewhere(listed) => {
            if listed {
                f.elsewhere.insert(name.to_string());
            } else {
                f.elsewhere.remove(name);
            }
            return;
        }
        Change::Gone => {
            index.runs.remove(name);
            return;
        }
        _ => {}
    }
    let e = index.runs.entry(name.to_string()).or_default();
    match change {
        Change::Counted(c) => e.counted = Some(*c),
        Change::Trials(t) => e.trials = Some(t),
        Change::Exit(x) => e.exit = Some(x),
        Change::NoCounted => e.counted = None,
        Change::NoTrials => e.trials = None,
        Change::Title(t) => e.title = t.filter(|t| !t.trim().is_empty()),
        Change::Relies(v) => e.relies = Some(v),
        Change::Tried(v) => e.tried = Some(v),
        Change::Review(v) => e.review = Some(v),
        Change::Again(ms) => e.again_ms = Some(ms),
        _ => {}
    }
    if *e == Entry::default() {
        index.runs.remove(name);
    }
}

impl Change {
    /// Which of the things kept under a name it is of, by a number of its own.
    fn thing(&self) -> u8 {
        match self {
            Change::Counted(_) | Change::NoCounted => 0,
            Change::Trials(_) | Change::NoTrials => 1,
            Change::Exit(_) => 2,
            Change::Title(_) => 3,
            Change::Relies(_) => 4,
            Change::Tried(_) => 5,
            Change::Review(_) => 6,
            Change::Again(_) => 7,
            // (all of a run's: `Fill::take`)
            Change::Gone => OF_A_RUN,
            Change::Baseline(_) => 9,
            Change::Findings(_) => 10,
            Change::Verdicts(_) => 11,
            Change::Import(_) => 12,
            Change::Mark(_) => 13,
            Change::Elsewhere(_) => 14,
            Change::Recorded(_) => 15,
        }
    }

    /// Whether `index` holds it already: nothing to write.
    fn held(&self, index: &Index, name: &str) -> bool {
        let f = &index.folder;
        let e = index.runs.get(name);
        fn same<T: PartialEq>(now: Option<&T>, v: &T) -> bool {
            now == Some(v)
        }
        match self {
            Change::Counted(c) => same(e.and_then(|e| e.counted.as_ref()), c),
            Change::Trials(t) => same(e.and_then(|e| e.trials.as_ref()), t),
            Change::Exit(x) => same(e.and_then(|e| e.exit.as_ref()), x),
            Change::NoCounted => e.is_none_or(|e| e.counted.is_none()),
            Change::NoTrials => e.is_none_or(|e| e.trials.is_none()),
            Change::Title(t) => {
                let t = t.as_ref().filter(|t| !t.trim().is_empty());
                e.and_then(|e| e.title.as_ref()) == t
            }
            Change::Relies(v) => same(e.and_then(|e| e.relies.as_ref()), v),
            Change::Tried(v) => same(e.and_then(|e| e.tried.as_ref()), v),
            Change::Review(v) => same(e.and_then(|e| e.review.as_ref()), v),
            Change::Again(ms) => same(e.and_then(|e| e.again_ms.as_ref()), ms),
            Change::Gone => e.is_none(),
            Change::Baseline(v) => f.baselines.get(name) == v.as_ref(),
            Change::Findings(v) => f.findings.get(name) == v.as_ref(),
            Change::Verdicts(v) => f.verdicts.get(name) == v.as_ref(),
            Change::Import(v) => f.imports.get(name) == v.as_ref(),
            Change::Mark(v) => f.marks.get(name) == v.as_ref(),
            Change::Elsewhere(listed) => f.elsewhere.contains(name) == *listed,
            Change::Recorded(v) => f.recorded.get(name) == v.as_ref(),
        }
    }
}

/// How many kinds of things a run's entry keeps ([`Change::thing`]).
const OF_A_RUN: u8 = 8;

/// How full of stale lines an index file is.
#[derive(Default)]
struct Fill {
    lines: usize,
    bytes: usize,
    /// The length of the last line about each thing, by the thing's hash:
    /// what a compacted file holds, about.
    live: std::collections::HashMap<u64, u32>,
    live_bytes: usize,
}

impl Fill {
    fn take(&mut self, name: &str, change: &Change, len: usize) {
        use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};
        let id = |thing: u8| BuildHasherDefault::<DefaultHasher>::default().hash_one((name, thing));
        self.lines += 1;
        self.bytes += len;
        if let Change::Gone = change {
            for thing in 0..OF_A_RUN {
                self.live_bytes -= self.live.remove(&id(thing)).unwrap_or(0) as usize;
            }
            return;
        }
        let was = self.live.insert(id(change.thing()), len as u32);
        self.live_bytes = self.live_bytes + len - was.unwrap_or(0) as usize;
    }

    /// Whether it is mostly stale: worth writing again. By its lines, and by
    /// its bytes past 64 KiB (53.0: a program's findings, kilobytes a line,
    /// were 9 MB of a file whose lines were few enough).
    fn stale(&self) -> bool {
        (self.lines > 64 && self.lines > 4 * self.live.len())
            || (self.bytes > 64 << 10 && self.bytes > 2 * self.live_bytes)
    }
}

/// An index read: what it holds, and how stale the file is (to know when to compact).
struct Read {
    stamp: Option<(u64, u64)>,
    fill: Fill,
    index: Arc<Index>,
    /// Whether the file was there and read (an index of nothing else).
    present: bool,
}

/// The indexes read in this process, by folder: read again only when the file changed.
static READ: std::sync::LazyLock<Mutex<std::collections::HashMap<PathBuf, Read>>> =
    std::sync::LazyLock::new(Default::default);

fn parse(bytes: &[u8]) -> (Index, Fill) {
    let mut index = Index::default();
    let mut fill = Fill::default();
    for l in bytes.split(|b| *b == b'\n').filter(|l| !l.is_empty()) {
        // a torn or unknown line is passed over: what it said is counted
        // again (and, unknown, kept by a compaction: not counted to one)
        if let Ok(Line { name, change }) = serde_json::from_slice(l) {
            fill.take(&name, &change, l.len() + 1);
            apply(&mut index, &name, change);
        }
    }
    (index, fill)
}

/// What the index of `dir` holds, read again only when it changed.
pub fn of(dir: &Path) -> Arc<Index> {
    load(dir).0
}

/// The folder's own name, whatever way it is said (`.`, a link, a whole
/// path): one read of its index a process.
fn named(dir: &Path) -> PathBuf {
    dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf())
}

/// [`of`], and whether the file was there and could be read: a folder
/// whose index is missing or unreadable holds nothing, but says nothing
/// either (of what was imported into it, say).
fn load(dir: &Path) -> (Arc<Index>, bool) {
    let file = dir.join(FILE);
    let stamp = crate::summary::stamp(&file);
    let dir = named(dir);
    let mut read = READ.lock();
    if let Some(r) = read.get(&dir)
        && r.stamp == stamp
    {
        return (r.index.clone(), r.present);
    }
    let bytes = std::fs::read(&file);
    let present = bytes.is_ok();
    let (index, fill) = bytes.map(|b| parse(&b)).unwrap_or_default();
    let index = Arc::new(index);
    read.insert(
        dir,
        Read {
            stamp,
            fill,
            index: index.clone(),
            present,
        },
    );
    (index, present)
}

/// Whether `run` was recorded into the runs folder `dir`: decided from
/// where the file really is (links followed) and from what the folder's
/// index says was imported, never from anything in the file, which
/// whoever made it wrote. Only a regular `.sonde` file directly in `dir`
/// that is no import was; and only when the index is there to say so: a
/// folder whose index is missing or cannot be read has every file from
/// elsewhere (an import would otherwise pass for a recording). A trial's
/// run, in `trials/`, is not directly in it.
pub fn recorded_in(dir: &Path, run: &Path) -> bool {
    let (Ok(file), Ok(dir)) = (run.canonicalize(), dir.canonicalize()) else {
        return false;
    };
    let name = file
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let inside = file.parent() == Some(dir.as_path()) && name.ends_with(".sonde") && file.is_file();
    let (index, present) = load(&dir);
    if !present {
        return false;
    }
    if inside {
        return !index.folder.imports.values().any(|n| *n == name);
    }
    // written elsewhere (`-o`): this sonde's while the file is the one it
    // wrote there, by its digest (a file put at that path later is not)
    let key = file.to_string_lossy();
    match index.folder.recorded.get(key.as_ref()) {
        Some(digest) => file.is_file() && digest_of(&file).as_deref() == Some(digest.as_str()),
        None => false,
    }
}

/// The SHA-256 of a file, read as a stream.
pub fn digest_of(file: &Path) -> Option<String> {
    use sha2::Digest;
    let mut hasher = sha2::Sha256::new();
    let mut f = std::fs::File::open(file).ok()?;
    let mut buf = vec![0u8; 1 << 16];
    loop {
        match std::io::Read::read(&mut f, &mut buf) {
            Ok(0) => break,
            Ok(n) => hasher.update(&buf[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return None,
        }
    }
    Some(hex::encode(hasher.finalize()))
}

/// Keeps that this sonde recorded `run` (written elsewhere with `-o`, now
/// at that path) as the file of SHA-256 `digest`, in the index of the runs
/// folder `runs`: [`recorded_in`] it while the file there is that one. The
/// digest is taken of the file as written, before it is put in its place.
pub fn note_recorded(runs: &Path, run: &Path, digest: String) {
    let (Ok(file), Ok(dir)) = (run.canonicalize(), runs.canonicalize()) else {
        return;
    };
    if file.parent() == Some(dir.as_path()) {
        return;
    }
    let name = file.to_string_lossy().into_owned();
    let _ = update(&dir, |_| (vec![(name, Change::Recorded(Some(digest)))], ()));
}

/// The folder a run is in, and its name there.
fn place(run: &Path) -> Option<(PathBuf, String)> {
    let name = run.file_name()?.to_string_lossy().into_owned();
    let dir = match run.parent() {
        Some(d) if !d.as_os_str().is_empty() => d.to_path_buf(),
        _ => PathBuf::from("."),
    };
    Some((dir, name))
}

/// What the index of its folder keeps of `run`.
/// Lists `run`, written outside the runs folder `runs` (`-o`), with that
/// folder's runs: `sonde runs` and the app show it (an agent's runs where
/// people look). A run inside it is listed already.
pub fn note_elsewhere(runs: &Path, run: &Path) {
    // (by its folder: the file may be written whole only when the run ends)
    let (Some((dir, name)), Ok(())) = (place(run), std::fs::create_dir_all(runs)) else {
        return;
    };
    let Ok(dir) = dir.canonicalize() else {
        return;
    };
    if Some(&dir) == runs.canonicalize().ok().as_ref() {
        return;
    }
    let name = dir.join(name).to_string_lossy().into_owned();
    let _ = update(runs, |now| {
        let fresh = !now.folder.elsewhere.contains(&name);
        (
            if fresh {
                vec![(name, Change::Elsewhere(true))]
            } else {
                Vec::new()
            },
            (),
        )
    });
}

/// The runs written elsewhere that the runs folder `runs` lists
/// ([`note_elsewhere`]) and are there (one being recorded may not be yet).
pub fn elsewhere(runs: &Path) -> Vec<PathBuf> {
    of(runs)
        .folder
        .elsewhere
        .iter()
        .map(PathBuf::from)
        .filter(|p| p.is_file())
        .collect()
}

/// The runs the folder `runs` lists: the `.sonde` files in it, then those
/// written elsewhere with `-o` that it lists ([`elsewhere`]), each with
/// whether it is one of those. What every list of a folder's runs reads.
pub fn runs(runs: &Path) -> Vec<(PathBuf, bool)> {
    let own = std::fs::read_dir(runs)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|x| x.to_str()) == Some("sonde"))
        .map(|p| (p, false));
    // each run once, a `.sonde` file (a run written with `-o out.json`, or a
    // listed path that is now the runs folder's own, is not listed again)
    let mut seen = std::collections::HashSet::new();
    own.chain(
        elsewhere(runs)
            .into_iter()
            .filter(|p| p.extension().and_then(|x| x.to_str()) == Some("sonde"))
            .map(|p| (p, true)),
    )
    .filter(|(p, _)| seen.insert(p.canonicalize().unwrap_or_else(|_| p.clone())))
    .collect()
}

/// Lets go of the runs written elsewhere that are no longer there.
pub fn forget_gone_elsewhere(runs: &Path) {
    let _ = update(runs, |now| {
        (
            now.folder
                .elsewhere
                .iter()
                .filter(|p| !Path::new(p).exists())
                .map(|p| (p.clone(), Change::Elsewhere(false)))
                .chain(
                    now.folder
                        .recorded
                        .keys()
                        .filter(|p| !Path::new(p).exists())
                        .map(|p| (p.clone(), Change::Recorded(None))),
                )
                .collect(),
            (),
        )
    });
}

pub fn get(run: &Path) -> Entry {
    place(run)
        .and_then(|(dir, name)| of(&dir).runs.get(&name).cloned())
        .unwrap_or_default()
}

/// Whether `file` ends in the middle of a line.
fn ends_open(file: &Path) -> bool {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut f) = std::fs::File::open(file) else {
        return false;
    };
    let mut last = [0u8; 1];
    f.seek(SeekFrom::End(-1)).is_ok() && f.read_exact(&mut last).is_ok() && last[0] != b'\n'
}

/// Holds the folder's `.index.lock` until dropped; `None` where it cannot
/// be taken (the change is written without it).
fn lock(dir: &Path) -> Option<std::fs::File> {
    let f = reqlog::private::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join(".index.lock"))
        .ok()?;
    f.lock().ok()?;
    Some(f)
}

/// Records a change to `run`'s entry. A failure to write is no error:
/// what was to be kept is reckoned again next time.
pub fn set(run: &Path, change: Change) {
    let Some((dir, name)) = place(run) else {
        return;
    };
    let _ = update(&dir, |_| (vec![(name, change)], ()));
}

/// Forgets what the index keeps of a file at `run`'s path ([`Change::Gone`],
/// written only when it keeps something): a new run put there is not the
/// file that was (39.0: a run recovered where a failed one was deleted
/// took its exit code).
pub fn forget(run: &Path) {
    let Some((dir, name)) = place(run) else {
        return;
    };
    let _ = update(&dir, |i| {
        let gone = i.runs.contains_key(&name);
        (
            gone.then_some((name, Change::Gone)).into_iter().collect(),
            (),
        )
    });
}

/// Folders this process only reads runs in ([`leave_alone`]).
static LEFT_ALONE: std::sync::LazyLock<Mutex<std::collections::HashSet<PathBuf>>> =
    std::sync::LazyLock::new(Default::default);

/// Has this process write nothing into the folder of `run` while it has no
/// index: a command that only reads a run (`show` of a file someone sent,
/// a test's fixtures) leaves no cache or history beside it. A folder sonde
/// records into has its index from the first run on, and is kept as ever.
pub fn leave_alone(run: &Path) {
    let Some((dir, _)) = place(run) else {
        return;
    };
    if !dir.join(FILE).exists()
        && let Ok(dir) = dir.canonicalize()
    {
        LEFT_ALONE.lock().insert(dir);
    }
}

/// Whether [`update`] leaves `dir` as it is.
fn left_alone(dir: &Path) -> bool {
    let set = LEFT_ALONE.lock();
    !set.is_empty()
        && !dir.join(FILE).exists()
        && dir.canonicalize().is_ok_and(|d| set.contains(&d))
}

/// Changes what the index of `dir` holds, from what it holds now: `f` is
/// given the index as it is under the folder's lock (the app and the CLI
/// may write at once), and says the changes to append. Nothing is written
/// to a folder that is not there.
pub fn update<T>(
    dir: &Path,
    f: impl FnOnce(&Index) -> (Vec<(String, Change)>, T),
) -> std::io::Result<T> {
    if !dir.is_dir() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("{} is no folder", dir.display()),
        ));
    }
    if left_alone(dir) {
        // what would change is worked out, and nothing is written
        return Ok(f(&of(dir)).1);
    }
    let held = lock(dir);
    let file = dir.join(FILE);
    // read as it is before the change: the change is then applied to it, not read again
    let (now, present) = load(dir);
    let before = crate::summary::stamp(&file);
    let (mut changes, out) = f(&now);
    // (two changes of one name in turn: each judged by the one before it)
    let mut names: Vec<&str> = changes.iter().map(|c| c.0.as_str()).collect();
    names.sort_unstable();
    // (a folder with no index yet gets one whatever is said: its being there
    // is what says that the files in it are no imports, `recorded_in`)
    if present && names.windows(2).all(|w| w[0] != w[1]) {
        changes.retain(|(name, change)| !change.held(&now, name));
    }
    let key = named(dir);
    if changes.is_empty() {
        // (left stale by an older version, or by many who only read it since)
        let stale = held.is_some() && READ.lock().get(&key).is_some_and(|r| r.fill.stale());
        if stale {
            compact(dir, &now);
        }
        return Ok(out);
    }
    drop(now);
    let mut lines = Vec::new();
    // a line a write left torn (a full disk, a crash) is ended first: the
    // change after it is a line of its own, not glued to it and lost
    if ends_open(&file) {
        lines.push(b'\n');
    }
    let mut sizes = Vec::with_capacity(changes.len());
    for (name, change) in &changes {
        let l = serde_json::to_vec(&Line {
            name: name.clone(),
            change: change.clone(),
        })?;
        lines.extend_from_slice(&l);
        lines.push(b'\n');
        sizes.push(l.len() + 1);
    }
    let written = reqlog::private::options()
        .append(true)
        .create(true)
        .open(&file)
        .and_then(|mut f| f.write_all(&lines));
    let mut read = READ.lock();
    if let Err(e) = written {
        read.remove(&key);
        return Err(e);
    }
    // what this process read is brought up to date, not read again
    let after = crate::summary::stamp(&file);
    match read.get_mut(&key) {
        Some(r) if r.stamp == before => {
            let index = Arc::make_mut(&mut r.index);
            for ((name, change), len) in changes.into_iter().zip(sizes) {
                r.fill.take(&name, &change, len);
                apply(index, &name, change);
            }
            r.stamp = after;
            r.present = true;
            // mostly stale: written again, one line a thing kept
            // (only under the lock: another process's line written between
            // the read and the rename would be lost)
            if held.is_some() && r.fill.stale() {
                let index = r.index.clone();
                drop(read);
                compact(dir, &index);
            }
        }
        _ => {
            read.remove(&key);
        }
    }
    Ok(out)
}

/// The lines a compacted index holds: one for each thing kept, in the
/// order [`compact`] writes them.
fn lines_of(index: &Index) -> Vec<(&str, Change)> {
    let mut out = Vec::new();
    for (name, e) in &index.runs {
        let name = name.as_str();
        if let Some(c) = &e.counted {
            out.push((name, Change::Counted(Box::new(c.clone()))));
        }
        if let Some(t) = &e.trials {
            out.push((name, Change::Trials(t.clone())));
        }
        if let Some(x) = e.exit {
            out.push((name, Change::Exit(x)));
        }
        if let Some(t) = &e.title {
            out.push((name, Change::Title(Some(t.clone()))));
        }
        if let Some(v) = &e.relies {
            out.push((name, Change::Relies(v.clone())));
        }
        if let Some(v) = &e.tried {
            out.push((name, Change::Tried(v.clone())));
        }
        if let Some(v) = &e.review {
            out.push((name, Change::Review(v.clone())));
        }
        // (53.0: a compaction let go of it)
        if let Some(ms) = e.again_ms {
            out.push((name, Change::Again(ms)));
        }
    }
    let f = &index.folder;
    let some = |v: &Value| Some(v.clone());
    out.extend(
        f.baselines
            .iter()
            .map(|(k, v)| (k.as_str(), Change::Baseline(Some(v.clone())))),
    );
    out.extend(
        f.findings
            .iter()
            .map(|(k, v)| (k.as_str(), Change::Findings(some(v)))),
    );
    out.extend(
        f.verdicts
            .iter()
            .map(|(k, v)| (k.as_str(), Change::Verdicts(some(v)))),
    );
    out.extend(
        f.imports
            .iter()
            .map(|(k, v)| (k.as_str(), Change::Import(Some(v.clone())))),
    );
    out.extend(
        f.marks
            .iter()
            .map(|(k, v)| (k.as_str(), Change::Mark(some(v)))),
    );
    out.extend(
        f.elsewhere
            .iter()
            .map(|k| (k.as_str(), Change::Elsewhere(true))),
    );
    out.extend(
        f.recorded
            .iter()
            .map(|(k, v)| (k.as_str(), Change::Recorded(Some(v.clone())))),
    );
    out
}

/// Writes the index again with one line for each thing kept (under the
/// lock, held by the caller).
fn compact(dir: &Path, index: &Index) {
    let file = dir.join(FILE);
    let mut out = Vec::new();
    // a line of a change this version does not know (a newer sonde's) is
    // kept as it was: only a torn line, no JSON at all, is let go
    if let Ok(now) = std::fs::read(&file) {
        for l in now.split(|b| *b == b'\n').filter(|l| !l.is_empty()) {
            if serde_json::from_slice::<Line>(l).is_err()
                && serde_json::from_slice::<serde::de::IgnoredAny>(l).is_ok()
            {
                out.extend_from_slice(l);
                out.push(b'\n');
            }
        }
    }
    for (name, change) in lines_of(index) {
        if let Ok(l) = serde_json::to_vec(&Line {
            name: name.to_string(),
            change,
        }) {
            out.extend_from_slice(&l);
            out.push(b'\n');
        }
    }
    let before = crate::summary::stamp(&file);
    if reqlog::private::replace(&file, &out).is_err() {
        return;
    }
    // what was read of it holds still, and is not read again
    let mut read = READ.lock();
    let key = named(dir);
    match read.get_mut(&key).filter(|r| r.stamp == before) {
        Some(r) => {
            r.fill = parse(&out).1;
            r.stamp = crate::summary::stamp(&file);
        }
        None => {
            read.remove(&key);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counted(requests: u64) -> Counted {
        serde_json::from_value(serde_json::json!({
            "version": crate::summary::COUNTED_VERSION, "len": 1, "modifiedNs": 1,
            "created": "2026-01-01T00:00:00Z", "endpoint": "e", "recording": true,
            "requests": requests, "errors": 0, "misses": 0, "seconds": 1.0,
            "bytesUp": 0, "bytesDown": 0, "shape": []
        }))
        .unwrap()
    }

    /// A folder's runs are its `.sonde` files and those it lists from
    /// elsewhere, each once: a file written with `-o out.json` is no run
    /// of the list (34.4.1 counted it in a program's history).
    #[test]
    fn a_folders_runs_are_sonde_files_each_once() {
        let data = tempfile::tempdir().unwrap();
        let runs_dir = data.path().join("runs");
        std::fs::create_dir_all(&runs_dir).unwrap();
        std::fs::write(runs_dir.join("a.sonde"), "{}").unwrap();
        std::fs::write(runs_dir.join("notes.txt"), "x").unwrap();
        let out = data.path().join("out");
        std::fs::create_dir_all(&out).unwrap();
        for name in ["b.sonde", "c.json"] {
            std::fs::write(out.join(name), "{}").unwrap();
            note_elsewhere(&runs_dir, &out.join(name));
        }
        note_elsewhere(&runs_dir, &out.join("b.sonde"));
        let mut names: Vec<(String, bool)> = runs(&runs_dir)
            .into_iter()
            .map(|(p, e)| (p.file_name().unwrap().to_string_lossy().into_owned(), e))
            .collect();
        names.sort();
        assert_eq!(
            names,
            vec![
                ("a.sonde".to_string(), false),
                ("b.sonde".to_string(), true)
            ]
        );
    }

    /// A line a write left torn is ended before the next change, which is
    /// then read (34.4.1 glued it to the torn line: both lost); a line of a
    /// change this version does not know is kept by a compaction.
    #[test]
    fn a_torn_line_loses_no_later_change_and_an_unknown_one_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.sonde");
        set(&a, Change::Exit(1));
        let file = dir.path().join(FILE);
        let unknown = r#"{"name":"x","change":{"future":1}}"#;
        let mut f = reqlog::private::options().append(true).open(&file).unwrap();
        f.write_all(format!("{unknown}\n").as_bytes()).unwrap();
        f.write_all(br#"{"name":"a.sonde","cha"#).unwrap();
        drop(f);
        READ.lock().remove(&named(dir.path()));
        set(&a, Change::Exit(2));
        READ.lock().remove(&named(dir.path()));
        assert_eq!(get(&a).exit, Some(2));
        // many changes: compacted, the unknown line kept, the torn one gone
        for n in 0..300 {
            set(&a, Change::Exit(n));
        }
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.lines().count() < 100, "compacted");
        assert!(text.contains(unknown), "{text}");
        assert!(!text.contains(r#""cha"#) || text.contains(r#""change""#));
        READ.lock().remove(&named(dir.path()));
        assert_eq!(get(&a).exit, Some(299));
    }

    #[test]
    fn the_last_change_holds_and_a_gone_run_is_forgotten() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.sonde");
        let b = dir.path().join("b.sonde");
        set(&a, Change::Counted(Box::new(counted(1))));
        set(&a, Change::Counted(Box::new(counted(2))));
        set(&a, Change::Exit(3));
        set(&b, Change::Trials(Vec::new()));
        assert_eq!(get(&a).counted.unwrap().requests, 2);
        assert_eq!(get(&a).exit, Some(3));
        assert_eq!(get(&b).trials, Some(Vec::new()));
        set(&b, Change::NoTrials);
        assert_eq!(get(&b), Entry::default());
        set(&a, Change::Gone);
        assert_eq!(get(&a), Entry::default());
        // another process reads the same from the file
        READ.lock().remove(&named(dir.path()));
        assert_eq!(get(&a), Entry::default());
        // one file in the folder, hidden: the folder lists its runs
        let names: Vec<String> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| !n.starts_with('.'))
            .collect();
        assert!(names.is_empty(), "{names:?}");
    }

    #[test]
    fn a_run_recorded_elsewhere_is_this_machines_while_it_is_the_file_it_wrote() {
        let dir = tempfile::tempdir().unwrap();
        let runs = dir.path().join("runs");
        let out = dir.path().join("out");
        std::fs::create_dir_all(&runs).unwrap();
        std::fs::create_dir_all(&out).unwrap();
        let run = out.join("before.sonde");
        std::fs::write(&run, "the run as written").unwrap();
        // listed, not yet kept as recorded: a path is no proof
        note_elsewhere(&runs, &run);
        assert!(!recorded_in(&runs, &run));
        note_recorded(&runs, &run, digest_of(&run).unwrap());
        assert!(recorded_in(&runs, &run));
        // a copy of it, or another file at its path, is anyone's
        let copy = out.join("copy.sonde");
        std::fs::copy(&run, &copy).unwrap();
        assert!(!recorded_in(&runs, &copy));
        std::fs::write(&run, "another file").unwrap();
        assert!(!recorded_in(&runs, &run));
        std::fs::write(&run, "the run as written").unwrap();
        assert!(recorded_in(&runs, &run));
        // kept through a compaction, forgotten once the file is gone
        compact(&runs, &of(&runs));
        READ.lock().remove(&named(dir.path()));
        assert!(recorded_in(&runs, &run));
        std::fs::remove_file(&run).unwrap();
        forget_gone_elsewhere(&runs);
        assert!(of(&runs).folder.recorded.is_empty());
    }

    #[test]
    fn a_run_is_recorded_here_only_when_the_index_is_there_to_say_it_is_no_import() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        let own = d.join("own.sonde");
        let imported = d.join("imported.sonde");
        std::fs::write(&own, "").unwrap();
        std::fs::write(&imported, "").unwrap();
        // no index (lost, or never written): every file is from elsewhere
        assert!(!recorded_in(d, &own));
        assert!(!recorded_in(d, &imported));
        // an index that cannot be read is no index either
        std::fs::create_dir(d.join(FILE)).unwrap();
        READ.lock().remove(&named(dir.path()));
        assert!(!recorded_in(d, &own));
        std::fs::remove_dir(d.join(FILE)).unwrap();
        // there and empty: nothing was imported
        std::fs::write(d.join(FILE), "").unwrap();
        assert!(recorded_in(d, &own) && recorded_in(d, &imported));
        update(d, |_| {
            (
                vec![(
                    "digest".into(),
                    Change::Import(Some("imported.sonde".into())),
                )],
                (),
            )
        })
        .unwrap();
        assert!(recorded_in(d, &own));
        assert!(!recorded_in(d, &imported));
        // not directly in the folder, not a run, not there
        std::fs::create_dir(d.join("trials")).unwrap();
        std::fs::write(d.join("trials/t.sonde"), "").unwrap();
        std::fs::write(d.join("notes.txt"), "").unwrap();
        assert!(!recorded_in(d, &d.join("trials/t.sonde")));
        assert!(!recorded_in(d, &d.join("notes.txt")));
        assert!(!recorded_in(d, &d.join("gone.sonde")));
        // the index removed: elsewhere again, though this process read it
        std::fs::remove_file(d.join(FILE)).unwrap();
        assert!(!recorded_in(d, &own));
    }

    #[test]
    fn a_first_change_makes_the_index_there() {
        let dir = tempfile::tempdir().unwrap();
        let own = dir.path().join("own.sonde");
        std::fs::write(&own, "").unwrap();
        assert!(!recorded_in(dir.path(), &own));
        set(&own, Change::Exit(0));
        assert!(recorded_in(dir.path(), &own));
    }

    /// 53.0: an index of 10 MB held nine of one program's findings, written
    /// whole on each run: past counting, its lines being few enough.
    #[test]
    fn a_change_of_nothing_is_not_written_and_stale_kilobytes_are_let_go() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(FILE);
        let size = || std::fs::metadata(&file).unwrap().len();
        let findings = |n: usize| {
            let v = serde_json::json!({ "n": n, "of": "x".repeat(3000) });
            vec![("etl".to_string(), Change::Findings(Some(v)))]
        };
        let a = dir.path().join("a.sonde");
        set(&a, Change::Again(12.5));
        update(dir.path(), |_| (findings(0), ())).unwrap();
        let first = size();
        for _ in 0..5 {
            update(dir.path(), |_| (findings(0), ())).unwrap();
            set(&a, Change::Again(12.5));
        }
        assert_eq!(size(), first, "the same again is not written");
        for n in 1..200 {
            update(dir.path(), |_| (findings(n), ())).unwrap();
            assert!(size() < 80 << 10, "{n}: {}", size());
        }
        READ.lock().remove(&named(dir.path()));
        assert_eq!(of(dir.path()).folder.findings["etl"]["n"], 199);
        assert_eq!(get(&a).again_ms, Some(12.5), "a compaction keeps all of it");
        // one an older version left so is written again by the next command
        // that would keep something there, though nothing changed
        let line = std::fs::read(&file).unwrap();
        std::fs::write(&file, line.repeat(40)).unwrap();
        set(&a, Change::Again(12.5));
        assert!(size() < 8 << 10, "{}", size());
        assert_eq!(get(&a).again_ms, Some(12.5));
    }

    /// Compacting keeps all a run has (a replay's reliances too), and only
    /// an index mostly of stale lines is compacted: one whose runs each
    /// keep several things is not written again on each change.
    #[test]
    fn compaction_keeps_everything_and_comes_only_when_most_lines_are_stale() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(FILE);
        let lines = || std::fs::read_to_string(&file).unwrap().lines().count();
        let relies = serde_json::json!([{"relies": "read-after-write", "verdict": "holds"}]);
        for i in 0..20 {
            let run = dir.path().join(format!("r{i}.sonde"));
            set(&run, Change::Counted(Box::new(counted(i))));
            set(&run, Change::Trials(Vec::new()));
            set(&run, Change::Exit(0));
            set(&run, Change::Title(Some(format!("run {i}"))));
            set(&run, Change::Relies(relies.clone()));
        }
        let o = dir.path().join("elsewhere.sonde");
        update(dir.path(), |_| {
            (
                vec![(
                    o.to_string_lossy().into_owned(),
                    Change::Recorded(Some("ab".into())),
                )],
                (),
            )
        })
        .unwrap();
        // 101 lines, each of a thing still kept: nothing to compact
        assert_eq!(lines(), 101);
        assert_eq!(lines_of(&of(dir.path())).len(), 101);
        let a = dir.path().join("r0.sonde");
        set(&a, Change::Exit(1));
        assert_eq!(lines(), 102, "written again with one line stale");
        // stale lines past four in five: compacted to the things kept
        for i in 0..400 {
            set(&a, Change::Exit(i));
        }
        assert!(lines() < 200, "{}", lines());
        READ.lock().remove(&named(dir.path()));
        let index = of(dir.path());
        assert_eq!(index.runs["r7.sonde"].relies, Some(relies));
        assert_eq!(index.runs.len(), 20);
        assert!(
            index
                .folder
                .recorded
                .contains_key(o.to_string_lossy().as_ref())
        );
        assert_eq!(lines_of(&index).len(), 101);
    }

    #[test]
    fn many_changes_are_compacted_to_a_line_a_run() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.sonde");
        for i in 0..200 {
            set(&a, Change::Counted(Box::new(counted(i))));
        }
        let lines = std::fs::read_to_string(dir.path().join(FILE))
            .unwrap()
            .lines()
            .count();
        assert!(lines < 100, "{lines} lines");
        READ.lock().remove(&named(dir.path()));
        assert_eq!(get(&a).counted.unwrap().requests, 199);
    }

    /// 21.0 kept baselines, findings, verdicts, titles and imports in a file
    /// each, each with a lock of its own: now all in the one index.
    #[test]
    fn the_folders_keeps_are_in_the_one_index_and_survive_compaction() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        let a = d.join("a.sonde");
        update(d, |_| {
            (
                vec![
                    ("etl".into(), Change::Baseline(Some("a.sonde".into()))),
                    (
                        "etl".into(),
                        Change::Findings(Some(serde_json::json!({"x": 1}))),
                    ),
                    ("etl".into(), Change::Verdicts(Some(serde_json::json!({})))),
                    ("digest".into(), Change::Import(Some("a.sonde".into()))),
                    ("a.sonde".into(), Change::Title(Some("nightly".into()))),
                ],
                (),
            )
        })
        .unwrap();
        for i in 0..200 {
            set(&a, Change::Exit(i));
        }
        READ.lock().remove(&named(dir.path()));
        let ix = of(d);
        assert_eq!(ix.folder.baselines["etl"], "a.sonde");
        assert_eq!(ix.folder.findings["etl"]["x"], 1);
        assert_eq!(ix.folder.imports["digest"], "a.sonde");
        assert_eq!(get(&a).title.as_deref(), Some("nightly"));
        assert_eq!(get(&a).exit, Some(199));
        // a read-change-write sees what is there under the lock
        let n = update(d, |ix| {
            (
                vec![("etl".into(), Change::Baseline(None))],
                ix.folder.baselines.len(),
            )
        })
        .unwrap();
        assert_eq!(n, 1);
        assert!(of(d).folder.baselines.is_empty());
        // one file and its lock: nothing else beside the runs
        let mut names: Vec<String> = std::fs::read_dir(d)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(names, [".index.jsonl", ".index.lock"]);
    }

    #[test]
    fn a_run_written_elsewhere_is_listed_by_its_path_until_it_is_gone() {
        let t = tempfile::tempdir().unwrap();
        let (runs, away) = (t.path().join("runs"), t.path().join("away"));
        std::fs::create_dir_all(&away).unwrap();
        let run = away.join("job.sonde");
        std::fs::write(&run, b"{}").unwrap();
        note_elsewhere(&runs, &run);
        // twice is once
        note_elsewhere(&runs, &run);
        assert_eq!(elsewhere(&runs), [run.canonicalize().unwrap()]);
        // one of the folder's own is listed already
        let own = runs.join("own.sonde");
        std::fs::write(&own, b"{}").unwrap();
        note_elsewhere(&runs, &own);
        assert_eq!(elsewhere(&runs).len(), 1);
        // kept through a compaction
        let index = of(&runs);
        compact(&runs, &index);
        assert_eq!(elsewhere(&runs).len(), 1);
        // not there yet (a recording written whole at its end): kept
        let later = away.join("later.sonde");
        note_elsewhere(&runs, &later);
        assert_eq!(elsewhere(&runs).len(), 1);
        std::fs::write(&later, b"{}").unwrap();
        assert_eq!(elsewhere(&runs).len(), 2);
        std::fs::remove_file(&run).unwrap();
        std::fs::remove_file(&later).unwrap();
        assert!(elsewhere(&runs).is_empty());
        forget_gone_elsewhere(&runs);
        assert!(of(&runs).folder.elsewhere.is_empty());
    }
}
