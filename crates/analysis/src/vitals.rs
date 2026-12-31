//! What the program itself was doing while it ran: the time its processes
//! computed and the memory they held, read by sonde a few times a second
//! ([`Watch`]), and the line of its code it was at, every few milliseconds,
//! as sonde's Python hook writes it (`crates/proxy/src/callers_hook.py`).
//!
//! It answers two things the requests alone cannot. Which line sent a
//! request of a client underneath C++ or Rust (Arrow, Polars, Delta, Lance),
//! that names none: the line the program was at as it was sent
//! ([`Vitals::name_callers`]). And what the program did while no request was
//! in flight: computed, or waited for something else ([`crate::why`]).
//!
//! Both are lines of the run's file beside its requests, written as they are
//! read (docs/dev/run-format.md).

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use reqlog::{Header, Record};
use serde::{Deserialize, Serialize};
use sonde_proxy::callers::{
    CALLER_BY_HEADER, CALLER_HEADER, FRAMES, LOOKED, PATH_HEADER, PID_HEADER, unescape,
};

use crate::profile::start_us;
use crate::run::RunWriter;

/// How the lines of a run's file that hold these begin.
pub const PLACES: &str = "{\"places\":";
pub const USAGE: &str = "{\"usage\":";

/// Where a Python process of the program was: `at` is spans of time
/// (`[from, to, line, call]`, µs after `time`, which is µs of the epoch), in
/// each of which it was seen at `line` (its main thread's own line) with
/// `call` the one line inside a call that may send requests (-1 none, -2
/// several at once; said `… via deltalake` where the call is a package's): both places of the process's `names`, which grow from
/// line to line of the file.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PlacesLine {
    pub pid: u32,
    pub time: i64,
    /// How many names the lines before said.
    #[serde(default)]
    pub known: usize,
    #[serde(default)]
    pub names: Vec<String>,
    /// Beside each of `names`, every frame of the program's own that led
    /// there, innermost first (45.0; empty: the name says it all).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<String>,
    #[serde(default)]
    pub at: Vec<[i64; 4]>,
    /// Beside each of `at`, what the process was doing ([`Doing`], 45.0).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub doing: Vec<u8>,
    /// Written between the turns of an event loop (Node.js), so not while
    /// one goes on (45.0).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub turns: bool,
    /// The stores that are not sonde it was seen to send S3 requests to: on
    /// a line of its own, with no `at` (52.0).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub elsewhere: Vec<Elsewhere>,
}

/// A client of the program's that sent signed S3 requests to a store that is
/// not sonde: they are not in the run ([`crate::pointed::elsewhere`]).
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Elsewhere {
    /// Its user agent.
    #[serde(default)]
    pub agent: String,
    /// The store's host, and its port when it is no usual one; empty where
    /// it is not known (DuckDB says none).
    #[serde(default)]
    pub host: String,
    /// The program's line that sent the first (empty: not known).
    #[serde(default)]
    pub at: String,
}

/// What a process of the program was doing, as its hook saw it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Doing {
    /// Not computing, and nothing says what it waited for.
    #[default]
    Unsaid,
    Computing,
    /// Loading its modules.
    Loading,
    Sleeping,
    /// Waiting for another thread, a lock or an event loop.
    Threads,
    /// In a call of the network.
    Network,
    /// Waiting for a process it started.
    Children,
    /// Making an S3 client (its service's model read, its classes built).
    Client,
}

impl Doing {
    fn of(code: u8) -> Doing {
        use Doing::*;
        [
            Unsaid, Computing, Loading, Sleeping, Threads, Network, Children, Client,
        ]
        .get(code as usize)
        .copied()
        .unwrap_or_default()
    }
}

/// What the program's processes used, summed: `at` is `[when, cpu,
/// memory]`, µs after `time`, µs of CPU since it started, KiB held.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct UsageLine {
    pub time: i64,
    #[serde(default)]
    pub at: Vec<[i64; 3]>,
}

/// One line of a run's file, of either kind.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Line {
    Places(PlacesLine),
    Usage(UsageLine),
}

impl Line {
    /// Whether a run's line is one of these.
    pub fn is(line: &[u8]) -> bool {
        line.starts_with(PLACES.as_bytes()) || line.starts_with(USAGE.as_bytes())
    }
}

/// A span of time a process was seen at one place, in µs of the epoch.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Span {
    pub from: i64,
    pub to: i64,
    line: i32,
    call: i32,
    pub doing: Doing,
}

/// One process's places, in time order.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Process {
    names: Vec<Arc<str>>,
    /// Beside each name, its whole path (empty: the name says it all).
    paths: Vec<Arc<str>>,
    pub spans: Vec<Span>,
}

/// Between a call's line and the package it calls.
const VIA: &str = " via ";
/// A line a request was called from, the path to it, and the process.
#[derive(Clone, Copy)]
struct Called<'a> {
    at: &'a Arc<str>,
    path: Option<&'a Arc<str>>,
    pid: Option<u32>,
}

/// Each frame of a caller or a path by another name.
pub(crate) fn by_frame(said: &str, token: &dyn Fn(&str) -> String) -> String {
    let frames: Vec<String> = said.split(FRAMES).map(token).collect();
    frames.join(FRAMES)
}

/// Several calls at once.
const SEVERAL: i32 = -2;
/// What [`CALLER_BY_HEADER`] says once redacted: a library known by name
/// ([`crate::tools::KNOWN`]), else that sonde looked.
pub(crate) fn redacted_by(value: &str) -> String {
    match value.split_once(' ') {
        Some((_, package)) if crate::tools::KNOWN.contains(&package) => value.into(),
        _ => LOOKED.into(),
    }
}
/// Two looks at a process this far apart say nothing of between them: the
/// program held its interpreter, or its machine slept.
const APART_US: i64 = 1_000_000;

impl Process {
    fn name(&self, i: i32) -> Option<&Arc<str>> {
        usize::try_from(i).ok().and_then(|i| self.names.get(i))
    }

    /// The line its main thread was at in one of its spans.
    pub fn line_of(&self, s: &Span) -> Option<&str> {
        self.name(s.line).map(|n| &**n)
    }

    /// The frames that led to it, innermost first.
    pub fn path_of(&self, s: &Span) -> Option<&str> {
        let i = usize::try_from(s.line).ok()?;
        let way = self.paths.get(i).filter(|p| !p.is_empty());
        way.or(self.names.get(i)).map(|n| &**n)
    }

    /// Whether it was inside a package's call in one of its spans, or in
    /// the standard library's.
    pub fn in_package(&self, s: &Span) -> bool {
        self.name(s.call).is_some_and(|n| n.contains(VIA))
    }

    /// Whether what it did at `t` may have sent a request: not a sleep, and
    /// of one it can only have asked for, a wait for another process.
    fn sends(&self, t: i64, asked: bool) -> bool {
        let i = self.spans.partition_point(|s| s.from <= t);
        let Some(s) = i.checked_sub(1).map(|i| &self.spans[i]) else {
            return false;
        };
        match asked {
            true => matches!(s.doing, Doing::Children | Doing::Network),
            false => s.doing != Doing::Sleeping,
        }
    }

    /// What `of` says at `t`: when the looks before and after it say the
    /// same. `Err` when they do not, or are too far apart.
    fn at(&self, t: i64, of: impl Fn(&Span) -> i32) -> Result<i32, ()> {
        let i = self.spans.partition_point(|s| s.from <= t);
        let before = i.checked_sub(1).map(|i| &self.spans[i]);
        match before {
            Some(s) if t <= s.to => Ok(of(s)),
            _ => {
                let (a, b) = (before.ok_or(())?, self.spans.get(i).ok_or(())?);
                (of(a) == of(b) && b.from - a.to <= APART_US)
                    .then(|| of(a))
                    .ok_or(())
            }
        }
    }
}

/// Whether a line can only have asked another process for what a client that
/// runs in `runtime` alone sent: it is none of that runtime's, and in no
/// package's call (which may well be what asks: pyspark's).
fn asked(line: Option<&Arc<str>>, runtime: Option<&[&str]>) -> bool {
    let (Some(line), Some(ends)) = (line, runtime) else {
        return false;
    };
    let file = line.split(':').next().unwrap_or(line);
    !line.contains(VIA) && !ends.iter().any(|e| file.ends_with(e))
}

/// What a run's file says of its program ([`self`]).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Vitals {
    /// Each Python process's places, by its id and when it began to be looked at.
    pub processes: BTreeMap<(u32, i64), Process>,
    /// When, the CPU used since the start (both µs), and the memory held (KiB).
    pub usage: Vec<[i64; 3]>,
    /// The stores that are not sonde it sent S3 requests to, in order.
    pub elsewhere: Vec<Elsewhere>,
}

impl Vitals {
    pub fn is_empty(&self) -> bool {
        self.processes.is_empty() && self.usage.is_empty() && self.elsewhere.is_empty()
    }

    /// Whether its hooks said what it did, not only where it was (44.0's
    /// said no more than that): else its CPU is all that tells.
    pub fn says_doing(&self) -> bool {
        let mut spans = self.processes.values().flat_map(|p| &p.spans);
        spans.any(|s| s.doing != Doing::Unsaid)
    }

    /// When the program was last seen, in µs of the epoch.
    pub fn seen_us(&self) -> Option<i64> {
        let places = self.processes.values().filter_map(|p| p.spans.last());
        let usage = self.usage.last().map(|u| u[0]);
        places.map(|s| s.to).chain(usage).max()
    }

    /// Adds a line of the file; those of a process come in its order.
    pub fn add(&mut self, line: Line) {
        match line {
            Line::Places(p) if !p.elsewhere.is_empty() => {
                for mut e in p.elsewhere {
                    e.at = unescape(&e.at);
                    if !self.elsewhere.contains(&e) {
                        self.elsewhere.push(e);
                    }
                }
            }
            Line::Places(p) => {
                let of = self.processes.entry((p.pid, p.time)).or_default();
                // (a line read twice, as a growing file is, says nothing new)
                let new = of.names.len().saturating_sub(p.known);
                of.names
                    .extend(p.names.iter().skip(new).map(|n| unescape(n).into()));
                let ways = of.paths.len().saturating_sub(p.known);
                of.paths
                    .extend(p.paths.iter().skip(ways).map(|n| unescape(n).into()));
                let doing = p.doing;
                for (i, [from, to, line, call]) in p.at.into_iter().enumerate() {
                    let s = Span {
                        from: p.time.saturating_add(from),
                        to: p.time.saturating_add(to),
                        line: line as i32,
                        call: call as i32,
                        doing: Doing::of(doing.get(i).copied().unwrap_or(0)),
                    };
                    match of.spans.last_mut() {
                        // (a clock set back: what it says out of order is not used)
                        Some(l) if s.from < l.to || s.to < s.from => {}
                        Some(l)
                            if (l.line, l.call, l.doing) == (s.line, s.call, s.doing)
                                && s.from - l.to <= APART_US =>
                        {
                            l.to = s.to;
                        }
                        _ => of.spans.push(s),
                    }
                }
            }
            Line::Usage(u) => {
                let time = u.time;
                self.usage.extend(
                    u.at.into_iter()
                        .map(|[at, cpu, mem]| [time.saturating_add(at), cpu, mem]),
                );
            }
        }
    }

    /// Says each place by another name: a run handed on says none of the
    /// program's (a package known by name stays: [`crate::tools::KNOWN`]).
    pub(crate) fn rename(&mut self, token: &dyn Fn(&str) -> String) {
        for p in self.processes.values_mut() {
            for n in &mut p.names {
                let (place, package) = match n.rsplit_once(VIA) {
                    Some((place, p)) => (place, Some(p)),
                    None => (&**n, None),
                };
                let mut said = by_frame(place, token);
                if let Some(p) = package.filter(|p| crate::tools::KNOWN.contains(p)) {
                    said.push_str(VIA);
                    said.push_str(p);
                }
                *n = said.into();
            }
            for w in p.paths.iter_mut().filter(|w| !w.is_empty()) {
                *w = by_frame(w, token).into();
            }
        }
        for e in &mut self.elsewhere {
            // (its client's name, no more of its agent)
            let client = sonde_proxy::callers::client(&e.agent)
                .filter(|c| sonde_proxy::callers::known_product(c));
            e.agent = client.map(|c| c + "/").unwrap_or_default();
            for s in [&mut e.host, &mut e.at] {
                if !s.is_empty() {
                    *s = by_frame(s, token);
                }
            }
        }
    }

    /// Puts the lines in order once all are read.
    pub fn settle(&mut self) {
        self.usage.sort_unstable();
        self.usage.dedup_by_key(|u| u[0]);
    }

    /// The program's own line inside a call at `t` (µs of the epoch), when
    /// its processes say one alone; the path to it, and the process, when
    /// it is one.
    ///
    /// `runtime`: where the request's client runs in one alone, its files'
    /// endings ([`sonde_proxy::callers::runtime_of`]). Of a process of
    /// another, only one that waits for another says its line of it: one it started, or
    /// one it asks over the network or through a package (55.0: a job that
    /// wrote to SQLite, started by Litestream, was said to send its uploads).
    fn call_at(&self, t: i64, runtime: Option<&[&str]>) -> Option<Called<'_>> {
        let mut one: Option<Called> = None;
        for ((pid, _), p) in &self.processes {
            let covers = p.spans.first().is_some_and(|s| s.from <= t)
                && p.spans.last().is_some_and(|s| t <= s.to);
            if !covers {
                continue;
            }
            match p.at(t, |s| s.call) {
                Err(()) | Ok(SEVERAL) => return None,
                Ok(i) if !p.sends(t, asked(p.name(i), runtime)) => {}
                Ok(i) => match (p.name(i), one) {
                    (Some(n), Some(o)) if n != o.at => return None,
                    (Some(_), Some(mut o)) => {
                        o.pid = None;
                        one = Some(o);
                    }
                    (Some(at), None) => {
                        one = Some(Called {
                            at,
                            path: p.paths.get(i as usize).filter(|w| !w.is_empty()),
                            pid: Some(*pid),
                        });
                    }
                    (None, _) => {}
                },
            }
        }
        one
    }

    /// Names the line that sent each request that names none: the one the
    /// program was at when it was sent, marked so ([`LOOKED`]).
    pub fn name_callers(&self, records: &mut [Record]) {
        if self.processes.values().all(|p| p.spans.is_empty()) {
            return;
        }
        let named = |r: &Record| {
            r.request_headers()
                .iter()
                .any(|h| h.name.eq_ignore_ascii_case(CALLER_HEADER))
        };
        // records share their lists: each list with each line is made once
        type Lists = Option<Arc<reqlog::Lists>>;
        let mut made: HashMap<(usize, *const u8), (Lists, Lists)> = HashMap::new();
        for r in records {
            if named(r) {
                continue;
            }
            let runtime = sonde_proxy::callers::runtime_of(r);
            let Some(at) = self.call_at(start_us(r), runtime) else {
                continue;
            };
            let of = r.lists.as_ref().map_or(0, |l| Arc::as_ptr(l) as usize);
            let Called { at, path, pid } = at;
            // (the list it was made from is held, so its address stays its own)
            let (_, with) = made.entry((of, at.as_ptr())).or_insert_with(|| {
                let mut one = Record {
                    lists: r.lists.clone(),
                    ..Default::default()
                };
                let (place, package) = match at.rsplit_once(VIA) {
                    Some((place, package)) => (place, format!("{LOOKED} {package}")),
                    None => (&**at, LOOKED.into()),
                };
                let headers = &mut one.lists_mut().request_headers;
                headers.push(Header::new(CALLER_HEADER, place));
                headers.push(Header::new(CALLER_BY_HEADER, package));
                if let Some(path) = path {
                    headers.push(Header::new(PATH_HEADER, &**path));
                }
                if let Some(pid) = pid {
                    headers.push(Header::new(PID_HEADER, pid.to_string()));
                }
                (r.lists.clone(), one.lists)
            });
            r.lists = with.clone();
        }
    }
}

// --- reading it as the program runs ---

/// How often the program's use is read: this at first, and as it runs
/// longer a [`PARTS`]th of its time (3,000 readings of the first minute, a
/// thousand or two for each ten times as long).
const EVERY: Duration = Duration::from_millis(20);
const PARTS: u32 = 3000;
/// How often its processes are looked for, and its hook's files read.
const LOOK: Duration = Duration::from_millis(250);
/// The most of a hook's file read at once, and the longest line of one.
const CHUNK: u64 = 4 << 20;

/// The variable that names the folder a program's hook writes to.
pub const FOLDER_VAR: &str = "SONDE_PROGRAM";

/// The folder of one run's hooks: its own, removed with it.
#[derive(Debug)]
pub struct Folder(PathBuf);

impl Folder {
    /// Made in `data_dir` (its user's alone); none when it cannot be: the
    /// run is recorded without it.
    pub fn make(data_dir: &Path) -> Option<Folder> {
        static MADE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = data_dir
            .join("program")
            .join(format!("{}-{n}", std::process::id()));
        // (one a killed sonde of the same id left is not this run's)
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.parent()?).ok()?;
        let mut make = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut make, 0o700);
        make.create(&dir).ok()?;
        Some(Folder(dir))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    /// The program's environment: where its hook writes.
    pub fn env(&self) -> (String, String) {
        (FOLDER_VAR.into(), self.0.to_string_lossy().into_owned())
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Where a running program is.
#[derive(Debug, Clone)]
pub struct Now {
    pub doing: Doing,
    pub place: Option<String>,
    /// The CPU its processes used since it began, in µs.
    pub cpu_us: i64,
    /// When its hook last said so: none of a program without one.
    looked: Option<Instant>,
    /// Its hook says it between the turns of its event loop alone.
    pub turns: bool,
}

impl Now {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Now {
        Now {
            doing: Doing::Unsaid,
            place: None,
            cpu_us: 0,
            looked: None,
            turns: false,
        }
    }

    /// How long its hook has said nothing, in seconds.
    pub fn silent_s(&self) -> f64 {
        self.looked.map_or(0.0, |t| t.elapsed().as_secs_f64())
    }
}

/// Reads a program as it runs, into its run's file, on a thread of its own
/// until [`Watch::end`].
pub struct Watch {
    now: Arc<Mutex<Option<Now>>>,
    stop: std::sync::mpsc::Sender<()>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Watch {
    /// The program is process `pid` (and what it starts); its hooks write
    /// to `folder`.
    pub fn begin(pid: Option<u32>, folder: Option<Folder>, writer: Arc<RunWriter>) -> Watch {
        let (stop, asked) = std::sync::mpsc::channel();
        let now: Arc<Mutex<Option<Now>>> = Arc::default();
        let says = now.clone();
        let thread = std::thread::Builder::new()
            .name("sonde-program".into())
            .spawn(move || watch(pid, folder, &writer, &asked, &says))
            .ok();
        Watch { now, stop, thread }
    }

    /// Where the program is, as last read.
    pub fn now(&self) -> Option<Now> {
        self.now.lock().ok()?.clone()
    }

    /// The program ended: what its hooks wrote last is read, and written.
    pub fn end(mut self) {
        let _ = self.stop.send(());
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn watch(
    pid: Option<u32>,
    folder: Option<Folder>,
    writer: &RunWriter,
    asked: &std::sync::mpsc::Receiver<()>,
    now: &Mutex<Option<Now>>,
) {
    let began = Instant::now();
    let mut tree = pid.and_then(Tree::of);
    let mut files = Files::default();
    let mut usage = UsageLine::default();
    let mut looked: Option<Instant> = None;
    loop {
        let looks = looked.is_none_or(|t| t.elapsed() >= LOOK);
        if let Some(tree) = &mut tree
            && let Some((cpu_us, kib, found)) = tree.read(looks)
        {
            let now = chrono::Utc::now().timestamp_micros();
            if usage.at.is_empty() {
                usage.time = now;
            }
            let now = now - usage.time;
            // processes found only now used theirs since they were last
            // looked for: over that time, not in one moment
            if found > 0
                && let Some(&[from, ..]) = usage.at.first()
            {
                for u in &mut usage.at {
                    let part = (u[0] - from) as f64 / (now - from).max(1) as f64;
                    u[1] += (found as f64 * part) as i64;
                }
            }
            usage.at.push([now, cpu_us, kib]);
        }
        if looks {
            looked = Some(Instant::now());
            if let Some(f) = &folder {
                files.read(f.path(), writer);
            }
            if let Ok(mut now) = now.lock() {
                let cpu = usage.at.last().map(|u| u[1]);
                let said = now.get_or_insert_with(Now::new);
                said.cpu_us = cpu.unwrap_or(said.cpu_us);
                if let Some((doing, place, when, turns)) = files.now.clone() {
                    (said.doing, said.place, said.looked) = (doing, place, Some(when));
                    said.turns = turns;
                }
            }
            if !usage.at.is_empty() {
                writer.write_vitals(Line::Usage(std::mem::take(&mut usage)));
            }
        }
        let every = EVERY.max(began.elapsed() / PARTS);
        if !matches!(
            asked.recv_timeout(every),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout)
        ) {
            break;
        }
    }
    if let Some(f) = &folder {
        files.read(f.path(), writer);
    }
    if !usage.at.is_empty() {
        writer.write_vitals(Line::Usage(usage));
    }
}

/// A program's processes and what they used, those that ended included.
struct Tree {
    root: sysinfo::Pid,
    system: sysinfo::System,
    /// Each process's CPU as last read, in ms.
    cpu: HashMap<sysinfo::Pid, u64>,
    pids: Vec<sysinfo::Pid>,
}

impl Tree {
    /// None where the system does not say.
    fn of(pid: u32) -> Option<Tree> {
        let root = sysinfo::Pid::from_u32(pid);
        Some(Tree {
            root,
            system: sysinfo::System::new().ok()?,
            cpu: HashMap::new(),
            pids: vec![root],
        })
    }

    /// The CPU they used so far (µs) and the memory they hold (KiB); with
    /// `look`, the processes started since are looked for first. None once
    /// all have ended. And of the CPU, that of the processes found just now.
    fn read(&mut self, look: bool) -> Option<(i64, i64, i64)> {
        let first = self.cpu.is_empty();
        use sysinfo::{ProcessRefreshKind, ProcessesToUpdate};
        if look {
            let kind = ProcessRefreshKind::nothing().without_tasks();
            self.system
                .refresh_processes_specifics(ProcessesToUpdate::All, true, kind);
            self.pids = vec![self.root];
            let mut children: HashMap<sysinfo::Pid, Vec<sysinfo::Pid>> = HashMap::new();
            for (pid, p) in self.system.processes() {
                if let Some(parent) = p.parent().filter(|_| p.thread_kind().is_none()) {
                    children.entry(parent).or_default().push(*pid);
                }
            }
            let mut i = 0;
            while let Some(pid) = self.pids.get(i) {
                if let Some(of) = children.remove(pid) {
                    self.pids.extend(of);
                }
                i += 1;
            }
        }
        let kind = ProcessRefreshKind::nothing()
            .without_tasks()
            .with_cpu()
            .with_memory();
        self.system
            .refresh_processes_specifics(ProcessesToUpdate::Some(&self.pids), true, kind);
        let mut memory = 0;
        let mut any = false;
        let mut found = 0;
        for pid in &self.pids {
            if let Some(p) = self.system.process(*pid) {
                any = true;
                memory += p.memory();
                if !first && !self.cpu.contains_key(pid) {
                    found += p.accumulated_cpu_time();
                }
                let was = self.cpu.entry(*pid).or_default();
                *was = (*was).max(p.accumulated_cpu_time());
            }
        }
        any.then(|| {
            (
                self.cpu.values().sum::<u64>() as i64 * 1000,
                (memory / 1024) as i64,
                found as i64 * 1000,
            )
        })
    }
}

/// The files the program's hooks write, each read on from where it was.
#[derive(Default)]
struct Files {
    read: HashMap<PathBuf, u64>,
    /// The file of the process that began it, its names so far, and where
    /// it said it was last, and when that was read.
    first: Option<(PathBuf, Vec<String>)>,
    now: Option<(Doing, Option<String>, Instant, bool)>,
}

impl Files {
    fn last(&mut self, path: &Path, line: &Line) {
        let Line::Places(p) = line else { return };
        if !p.elsewhere.is_empty() {
            return;
        }
        let (first, names) = self
            .first
            .get_or_insert_with(|| (path.to_path_buf(), Vec::new()));
        if first != path {
            return;
        }
        names.extend(p.names.iter().map(|n| unescape(n)));
        let Some(at) = p.at.last() else { return };
        let place = usize::try_from(at[2]).ok().and_then(|i| names.get(i));
        // (a comprehension's callers are said of it elsewhere)
        let place = place.and_then(|n| n.split(FRAMES).next());
        let doing = Doing::of(p.doing.last().copied().unwrap_or(0));
        self.now = Some((doing, place.map(str::to_string), Instant::now(), p.turns));
    }

    fn read(&mut self, dir: &Path, writer: &RunWriter) {
        use std::io::{Read, Seek, SeekFrom};
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut paths: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "places"))
            .collect();
        paths.sort();
        for path in paths {
            let mut from = self.read.get(&path).copied().unwrap_or_default();
            let Ok(mut f) = std::fs::File::open(&path) else {
                continue;
            };
            loop {
                let mut buf = Vec::new();
                if f.seek(SeekFrom::Start(from)).is_err()
                    || (&mut f).take(CHUNK).read_to_end(&mut buf).is_err()
                {
                    break;
                }
                let Some(end) = buf.iter().rposition(|&b| b == b'\n') else {
                    break;
                };
                for line in buf[..end].split(|&b| b == b'\n') {
                    // the program may write there too: what is no line of
                    // the hook's is not the run's
                    if let Ok(l @ Line::Places(_)) = serde_json::from_slice::<Line>(line) {
                        self.last(&path, &l);
                        writer.write_vitals(l);
                    }
                }
                from += end as u64 + 1;
            }
            self.read.insert(path, from);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{DateTime, Utc};

    fn places(known: usize, names: &[&str], at: &[[i64; 4]]) -> Line {
        Line::Places(PlacesLine {
            pid: 7,
            time: 1_000_000,
            known,
            names: names.iter().map(|n| n.to_string()).collect(),
            at: at.to_vec(),
            ..Default::default()
        })
    }

    fn sent(id: u64, at_us: i64) -> Record {
        Record {
            id,
            time: DateTime::<Utc>::from_timestamp_micros(1_000_000 + at_us).unwrap(),
            ..Default::default()
        }
    }

    #[test]
    fn a_request_is_the_line_the_program_was_at_when_that_is_one_line() {
        let mut v = Vitals::default();
        let first = places(
            0,
            &["a.py:1 f", "a.py:2 f via deltalake"],
            &[[0, 100, 0, 0], [200, 300, 1, 1]],
        );
        v.add(first.clone());
        v.add(first); // read again
        v.add(places(2, &[], &[[310, 400, 1, 1], [410, 500, 1, -2]]));
        v.add(places(
            2,
            &["b.py:9 g"],
            &[[510, 600, 1, -1], [610, 700, 2, 2]],
        ));
        let mut rs: Vec<Record> = [50, 150, 250, 305, 450, 550, 650, 900]
            .iter()
            .enumerate()
            .map(|(i, t)| sent(i as u64, *t))
            .collect();
        // one that names its own keeps it
        rs.push(sent(99, 50));
        rs[8]
            .lists_mut()
            .request_headers
            .push(Header::new(CALLER_HEADER, "own.py:3 h"));
        v.name_callers(&mut rs);
        let named: Vec<Option<String>> = rs.iter().map(sonde_proxy::callers::caller).collect();
        let said = |s: &str| Some(s.to_string());
        assert_eq!(
            named,
            vec![
                said("a.py:1 f"),
                None, // between two lines
                said("a.py:2 f"),
                said("a.py:2 f"),
                None, // several at once
                None, // in no call
                said("b.py:9 g"),
                None, // after the last look
                said("own.py:3 h"),
            ]
        );
        assert!(sonde_proxy::callers::looked(&rs[0]) && !sonde_proxy::callers::looked(&rs[8]));
        assert_eq!(sonde_proxy::callers::package(&rs[2]), Some("deltalake"));
        // the same line is one list, shared
        assert!(Arc::ptr_eq(
            rs[2].lists.as_ref().unwrap(),
            rs[3].lists.as_ref().unwrap()
        ));
    }

    /// Litestream runs a job that writes to SQLite: the job sends nothing.
    #[test]
    fn a_program_of_another_runtime_is_named_only_by_what_waits_for_it() {
        let named = |agent: &str, line: &str, doing: Doing| {
            let mut l = places(0, &[line], &[[0, 100, 0, 0]]);
            if let Line::Places(p) = &mut l {
                p.doing = vec![doing as u8];
            }
            let mut v = Vitals::default();
            v.add(l);
            let mut r = sent(1, 50);
            let headers = &mut r.lists_mut().request_headers;
            headers.push(Header::new("user-agent", agent));
            let mut rs = [r];
            v.name_callers(&mut rs);
            sonde_proxy::callers::caller(&rs[0]).is_some()
        };
        let go = "aws-sdk-go-v2/1.41.0 os/linux lang/go#1.27 api/s3#1.90.0";
        for (agent, line, doing, said) in [
            (go, "w.py:3 <module>", Doing::Sleeping, false),
            (go, "w.py:3 <module>", Doing::Computing, false),
            (go, "w.py:3 <module>", Doing::Children, true),
            (go, "w.py:3 <module>", Doing::Network, true),
            ("rclone/v1.70", "w.js:3 f", Doing::Unsaid, false),
            (
                "Hadoop 3.4, aws-sdk-java/2.29",
                "e.py:3 f via pyspark",
                Doing::Unsaid,
                true,
            ),
            ("aws-sdk-java/2.29", "Etl.java:3 main", Doing::Unsaid, true),
            ("aws-sdk-js/3.1", "etl.ts:3 main", Doing::Unsaid, true),
            // a library that any program may hold, and what no line sends
            ("object_store/0.13", "e.py:3 f", Doing::Computing, true),
            ("object_store/0.13", "e.py:3 f", Doing::Sleeping, false),
        ] {
            assert_eq!(named(agent, line, doing), said, "{agent} {line} {doing:?}");
        }
    }

    #[test]
    fn two_processes_at_two_lines_name_none() {
        let mut v = Vitals::default();
        v.add(places(0, &["a.py:1 f"], &[[0, 100, 0, 0]]));
        let mut other = PlacesLine {
            pid: 8,
            time: 1_000_000,
            known: 0,
            names: vec!["a.py:2 g".into()],
            at: vec![[0, 100, 0, 0]],
            ..Default::default()
        };
        v.add(Line::Places(other.clone()));
        let mut rs = vec![sent(1, 50)];
        v.name_callers(&mut rs);
        assert_eq!(sonde_proxy::callers::caller(&rs[0]), None);
        // at the same line, that one
        let mut v = Vitals::default();
        v.add(places(0, &["a.py:1 f"], &[[0, 100, 0, 0]]));
        other.names = vec!["a.py:1 f".into()];
        v.add(Line::Places(other));
        v.name_callers(&mut rs);
        assert_eq!(
            sonde_proxy::callers::caller(&rs[0]).as_deref(),
            Some("a.py:1 f")
        );
    }

    #[test]
    fn a_line_reads_back_as_it_was_written() {
        let l = Line::Usage(UsageLine {
            time: 5,
            at: vec![[1, 2, 3]],
        });
        let text = serde_json::to_string(&l).unwrap();
        assert!(
            Line::is(text.as_bytes()) && text.starts_with(USAGE),
            "{text}"
        );
        assert_eq!(serde_json::from_str::<Line>(&text).unwrap(), l);
        let text = serde_json::to_string(&places(0, &["a"], &[])).unwrap();
        assert!(
            Line::is(text.as_bytes()) && text.starts_with(PLACES),
            "{text}"
        );
    }
}
