//! Run files (`.sonde`): one JSON header line, then one redacted record
//! per line. Written as requests happen, a batch at most every
//! [`FLUSH_EVERY`], so a crash keeps all but the last moment.
//! The format is a contract (docs/dev/run-format.md): a field may be added
//! within a version, and readers pass over fields they do not know; a change
//! that would mislead an older reader is a new [`VERSION`], which that reader
//! refuses by name ([`RunHeader::readable`]).

use std::fs::File;
use std::io::{BufRead, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use parking_lot::{Condvar, Mutex};
use reqlog::{Record, Sink};
use serde::{Deserialize, Serialize};

pub const FORMAT: &str = "sonde-run";
/// The format's version: what this sonde writes, and the only one it reads.
pub const VERSION: u32 = 3;
/// The oldest format it reads too: 2 is 3 without what a run says of its
/// program ([`crate::vitals`]), a line an older reader could not pass over.
pub const OLDEST: u32 = 2;

/// The first line of a run file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunHeader {
    pub format: String,
    pub version: u32,
    /// The sonde that wrote it (its version): a reader that cannot read the
    /// file names it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sonde: Option<String>,
    pub created: DateTime<Utc>,
    /// The endpoint the requests went to (its id and URL, never credentials).
    pub endpoint: String,
    pub url: String,
    pub region: String,
    /// The recorded command line, when sonde started it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// The program's name, when it was given one (`sonde.toml`'s
    /// `[program] name`, or `--name`): its runs and its baseline go by it,
    /// whatever its arguments were this time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The folder the command ran in: running it again runs it there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    /// The commit the program's code was at, when that folder is a git
    /// repository (or CI says): a run is tied to the change that made it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git: Option<GitStamp>,
    /// The fault scenario the run was put through (a trial), and the file
    /// name of the clean run it is a trial of.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scenario: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trial_of: Option<String>,
    /// Its requests' times are to the second (an imported log's): where in
    /// its second each began is not known. They are spread over it in the
    /// log's order, and what depends on it (how many were in flight at
    /// once, which waited for which) is not said of such a run.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub whole_seconds: bool,
    /// When a log import's own requests begin, where it holds earlier ones
    /// too (an upload the import before left open, 56.0): what it spans,
    /// and a month of it, is counted from here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logged_from: Option<chrono::DateTime<chrono::Utc>>,
    /// How a store named for the run alone (`--url`) was reached:
    /// path-style, and the file of its own authorities (the file's path,
    /// never what is in it). Recording the program again needs them said
    /// again; a configured endpoint keeps its own.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub path_style: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ca_file: Option<String>,
    /// The program was served TLS (`--tls`, `[record] tls`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub tls: bool,
    /// The policy it was recorded under (`allow`, `no-delete`,
    /// `read-only`): what the program was let do.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub policy: Option<String>,
    /// How long each request was held before it was sent on, in ms (`--latency`,
    /// 45.0): the demo store answering as far away as a store in a region.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latency_ms: Option<f64>,
    /// When the program sonde started began, and how long it ran to its
    /// exit: its time, the requests' a part of it. Written as the run is
    /// finished ([`finish`]); none for an import, a replay, `--listen`, a
    /// run before 34.7.0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program_start: Option<DateTime<Utc>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program_ms: Option<f64>,
    /// The code it ended with (128 and the signal's number for one ended by
    /// a signal), written with them (48.0): a trial's run says how its
    /// program ended wherever its file goes.
    #[serde(default, rename = "exitCode", skip_serializing_if = "Option::is_none")]
    pub program_exit: Option<i32>,
    /// The findings of the run's timing alone (requests one after another)
    /// its program's run before had, by identity, as `sonde run` and the
    /// app's Run found them when it began ([`crate::fixloop::hold`]): each is found in this run down to half its threshold
    /// ([`crate::episode::held_observations`]). Written once, so the run
    /// says the same whenever it is read (38.0).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub held_findings: Vec<String>,
    /// What its program's newest run limited by its client's concurrency
    /// was offered ([`crate::pool::Tried`]), as `sonde run` and the app's
    /// Run read it when it began: a larger pool that made the run no faster is the store's
    /// limit, and a pool said not to help is held so (39.0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pool_before: Option<crate::pool::Tried>,
    /// The run did not end whole: a recording is written so as it begins
    /// and [`finish`]ed without it, so one sonde was stopped in (killed, its
    /// machine down) keeps it, as does one that lost requests (a full
    /// disk). Such a run is said so, and is never the run another is
    /// compared with (39.0).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub incomplete: bool,
}

/// The commit a run's code was at.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitStamp {
    pub commit: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// Changes not committed yet: the run is of more than the commit.
    #[serde(default)]
    pub dirty: bool,
}

/// The commit `dir` is at: git's own answer, or CI's (`GITHUB_SHA`) where
/// git is not there to ask.
pub fn git_stamp(dir: &Path) -> Option<GitStamp> {
    let git = |args: &[&str]| -> Option<String> {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .output()
            .ok()?;
        out.status
            .success()
            .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
    };
    if let Some(commit) = git(&["rev-parse", "HEAD"]).filter(|c| c.len() >= 7) {
        let branch =
            git(&["rev-parse", "--abbrev-ref", "HEAD"]).filter(|b| !b.is_empty() && b != "HEAD");
        let dirty =
            git(&["status", "--porcelain", "--untracked-files=no"]).is_some_and(|s| !s.is_empty());
        return Some(GitStamp {
            commit,
            branch,
            dirty,
        });
    }
    let commit = std::env::var("GITHUB_SHA").ok().filter(|c| c.len() >= 7)?;
    let branch = ["GITHUB_HEAD_REF", "GITHUB_REF_NAME"]
        .iter()
        .find_map(|k| std::env::var(k).ok().filter(|b| !b.is_empty()));
    Some(GitStamp {
        commit,
        branch,
        dirty: false,
    })
}

/// A run's header alone, from its first line (compressed or not). A command
/// asks the same runs more than once (which was before this one, which are of
/// its program), of thousands where a machine has recorded so many: one read
/// is remembered while its file is as it was, and was not written just now
/// (a second writing may leave the same length and time).
pub fn read_header(path: &Path) -> Option<RunHeader> {
    use std::collections::HashMap;
    use std::time::{Duration, SystemTime};
    type Read = HashMap<std::path::PathBuf, (u64, SystemTime, Option<RunHeader>)>;
    static READ: std::sync::LazyLock<parking_lot::Mutex<Read>> =
        std::sync::LazyLock::new(Default::default);
    let is = std::fs::metadata(path).ok()?;
    let written = is
        .modified()
        .ok()
        .filter(|t| t.elapsed().is_ok_and(|ago| ago > Duration::from_secs(2)));
    if let Some(written) = written
        && let Some((len, at, header)) = READ.lock().get(path)
        && (*len, *at) == (is.len(), written)
    {
        return header.clone();
    }
    let header = first_line(path).and_then(|line| serde_json::from_slice(&line).ok());
    if let Some(written) = written {
        let mut read = READ.lock();
        if read.len() >= 10_000 {
            read.clear();
        }
        read.insert(path.to_path_buf(), (is.len(), written, header.clone()));
    }
    header
}

/// The runs at `paths` whose header can be read, each with it, in their
/// order: of a folder that knows thousands (each run an agent wrote with
/// `-o` is one), read a part a processor at once.
pub fn read_headers(paths: Vec<std::path::PathBuf>) -> Vec<(std::path::PathBuf, RunHeader)> {
    let of = |paths: &[std::path::PathBuf]| -> Vec<_> {
        let read = |p: &std::path::PathBuf| Some((p.clone(), read_header(p)?));
        paths.iter().filter_map(read).collect()
    };
    const WORTH: usize = 200;
    let at_once = std::thread::available_parallelism().map_or(1, |n| n.get().min(4));
    if paths.len() < WORTH || at_once == 1 {
        return of(&paths);
    }
    std::thread::scope(|s| {
        let parts: Vec<_> = paths
            .chunks(paths.len().div_ceil(at_once))
            .map(|part| s.spawn(|| of(part)))
            .collect();
        parts
            .into_iter()
            .flat_map(|p| p.join().unwrap_or_else(|e| std::panic::resume_unwind(e)))
            .collect()
    })
}

/// A run's first line alone: no more of the file is read, or decompressed,
/// than a block (a run's own reader, [`Lines`], takes a megabyte at once).
fn first_line(path: &Path) -> Option<Vec<u8>> {
    let mut file = BufReader::with_capacity(4 << 10, File::open(path).ok()?);
    let gz = file.fill_buf().ok()?.starts_with(&[0x1f, 0x8b]);
    let mut line = Vec::new();
    // (what an unreadable end leaves is judged by whether it parses)
    let _ = if gz {
        let whole = flate2::bufread::MultiGzDecoder::new(file);
        BufReader::with_capacity(4 << 10, whole).read_until(b'\n', &mut line)
    } else {
        file.read_until(b'\n', &mut line)
    };
    Some(line)
}

/// A run's first line as it is written (what tells one recording from
/// another written in its place).
pub fn header_line(path: &Path) -> Option<String> {
    let mut lines = Lines::open(path).ok()?;
    Some(String::from_utf8_lossy(lines.line().ok()??).into_owned())
}

impl RunHeader {
    /// A run's header: the endpoint's URL as it may be kept, without the
    /// password of its authority (`https://me:pw@host` is `https://me@host`).
    pub fn new(endpoint: &str, url: &str, region: &str, command: Option<String>) -> Self {
        RunHeader {
            format: FORMAT.into(),
            version: VERSION,
            sonde: Some(env!("CARGO_PKG_VERSION").into()),
            created: Utc::now(),
            endpoint: endpoint.into(),
            url: reqlog::redact::redact_url(url),
            region: region.into(),
            command,
            name: None,
            cwd: None,
            git: None,
            scenario: None,
            trial_of: None,
            whole_seconds: false,
            logged_from: None,
            latency_ms: None,
            path_style: false,
            ca_file: None,
            tls: false,
            policy: None,
            program_start: None,
            program_ms: None,
            program_exit: None,
            held_findings: Vec::new(),
            pool_before: None,
            incomplete: false,
        }
    }

    /// Whether this sonde reads the file: its format, at a version from
    /// [`OLDEST`] to [`VERSION`]. Any other is refused by name, never read as far as
    /// it goes: a field whose meaning changed would be read in its old one.
    pub fn readable(&self) -> Result<(), String> {
        if self.format != FORMAT {
            return Err(format!("not a sonde run (format {:?})", self.format));
        }
        if !(OLDEST..=VERSION).contains(&self.version) {
            let by = self
                .sonde
                .as_deref()
                .map_or("another sonde".to_string(), |v| format!("sonde {v}"));
            let then = if self.version > VERSION {
                ": update sonde to read it"
            } else {
                ""
            };
            return Err(format!(
                "written by {by}, format {}; this sonde ({}) reads formats {OLDEST} and {VERSION}{then}",
                self.version,
                env!("CARGO_PKG_VERSION")
            ));
        }
        Ok(())
    }

    /// Whether the run was recorded from a program's own requests
    /// (`sonde run`, `proxy`, `watch`): not a replay, an import or a trial.
    /// "The newest run" is the newest of these.
    pub fn is_recording(&self) -> bool {
        self.scenario.is_none()
            && self.trial_of.is_none()
            && self
                .command
                .as_deref()
                .is_none_or(|c| !c.starts_with("replay of ") && !c.starts_with("imported from "))
    }

    /// The folder the program runs in, and the commit its code is at there.
    pub fn ran_in(mut self, dir: &Path) -> Self {
        self.cwd = Some(dir.to_string_lossy().into_owned());
        self.git = git_stamp(dir);
        self
    }
}

/// A chunk of the recorded program's output (terminal text, escape codes
/// included), when it arrived.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LogChunk {
    pub time: DateTime<Utc>,
    pub text: String,
}

/// A log line in a run file: `{"log": {"time", "text"}}`, beside the
/// records.
#[derive(Serialize, Deserialize)]
struct LogLine {
    log: LogChunk,
    /// The request before whose answer the program did not take (47.0): the
    /// text says so for a sonde that does not know this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    unheard: Option<reqlog::Unheard>,
}

/// What a log line of a run file says of a request before it.
pub(crate) fn unheard_in(line: &[u8]) -> Option<reqlog::Unheard> {
    if !line.windows(9).any(|w| w == b"\"unheard\"") {
        return None;
    }
    serde_json::from_slice::<LogLine>(line).ok()?.unheard
}

/// Appends records to a run file. Each record is redacted, turned to JSON
/// and written on a thread of the writer's own, in batches: what comes in
/// within [`FLUSH_EVERY`] (at most [`BATCH_LINES`] lines, [`BATCH_BYTES`])
/// is one write, so a request never waits on the disk, and a crash loses at
/// most that batch (the file may end in part of a line: its last, torn, as
/// a killed recorder's is). [`RunWriter::flush`] waits for all sent before
/// it; dropped, the writer writes what is left. A write that fails is not
/// retried, and nothing is written after it: the first error is kept, and
/// the requests not written are counted, for the recording's end to say
/// ([`RunWriter::not_written`]).
pub struct RunWriter {
    /// The file and what was not written to it: the writer thread's while
    /// it writes a batch.
    out: Arc<Mutex<Out>>,
    queue: Arc<Queue>,
    thread: Option<std::thread::JoinHandle<()>>,
    /// Requests sent after [`RunWriter::seal`]: not written.
    late: std::sync::atomic::AtomicU64,
    /// The file held while it is written ([`live`]): a lock no other
    /// process takes whole while this one lives (none where locks are not
    /// kept: Windows).
    lock: Option<File>,
}

/// How long a record waits at most before it is written: what a live
/// reader of the file (the app) may lag behind the recording, and what a
/// crash may lose.
pub const FLUSH_EVERY: Duration = Duration::from_millis(50);
/// The most lines a batch holds, and the most bytes of them.
pub const BATCH_LINES: usize = 1024;
pub const BATCH_BYTES: usize = 1 << 20;
/// The most records sent and not yet taken by the writer: one sent faster
/// than the disk takes them waits for it (as it did for each write), and
/// the records are not held in memory.
const QUEUED: usize = 2 * BATCH_LINES;

enum Job {
    Record(Box<Record>),
    Log(LogLine),
    Vitals(crate::vitals::Line),
    /// Write all sent before it and flush, then say how the flush went.
    Flush(std::sync::mpsc::SyncSender<std::io::Result<()>>),
}

/// What is sent to the writer thread. A sender wakes it only when it waits
/// for a batch's first line, a flush is asked or a batch is full: one
/// wake a batch, not one a record.
struct Queue {
    jobs: Mutex<Jobs>,
    /// The writer thread waits here for work.
    work: Condvar,
    /// A sender waits here for room.
    room: Condvar,
}

#[derive(Default)]
struct Jobs {
    sent: Vec<Job>,
    /// The writer waits for a batch's first line.
    idle: bool,
    /// A flush was asked: the batch is written now.
    now: bool,
    /// The recording ended ([`RunWriter::seal`]): no further records are queued.
    sealed: bool,
    /// Dropped: what is left is written, and the thread ends.
    closed: bool,
    /// The thread ended: nothing sent is written.
    gone: bool,
}

struct Out {
    file: BufWriter<Box<dyn Write + Send>>,
    /// Requests not written, and the first error.
    lost: u64,
    why: Option<String>,
}

/// Lines turned to JSON, to be written in one.
#[derive(Default)]
struct Batch {
    buf: Vec<u8>,
    /// Where each line ends in `buf`, and whether it is a request's.
    ends: Vec<(usize, bool)>,
    /// A line that could not be turned to JSON: why. It and the requests
    /// after it in the batch are not written (`lost`).
    stop: Option<String>,
    lost: u64,
}

impl Batch {
    fn add(&mut self, value: &impl Serialize, request: bool) {
        if self.stop.is_some() {
            self.lost += request as u64;
            return;
        }
        let from = self.buf.len();
        match serde_json::to_writer(&mut self.buf, value) {
            Ok(()) => {
                self.buf.push(b'\n');
                self.ends.push((self.buf.len(), request));
            }
            Err(e) => {
                self.buf.truncate(from);
                self.stop = Some(e.to_string());
                self.lost += request as u64;
            }
        }
    }

    fn full(&self) -> bool {
        self.ends.len() >= BATCH_LINES || self.buf.len() >= BATCH_BYTES
    }
}

impl Out {
    /// Writes a batch in one, and flushes it; an error is kept, the first
    /// one, and ends the writing: the requests not wholly written are
    /// counted.
    fn write(&mut self, b: &mut Batch) {
        let batch = std::mem::take(b);
        if self.why.is_some() {
            self.lost += batch.ends.iter().filter(|(_, r)| *r).count() as u64 + batch.lost;
            return;
        }
        let mut done = 0;
        let mut failed = None;
        while done < batch.buf.len() {
            match self.file.write(&batch.buf[done..]) {
                Ok(0) => {
                    failed = Some(std::io::Error::from(std::io::ErrorKind::WriteZero));
                    break;
                }
                Ok(n) => done += n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => {
                    failed = Some(e);
                    break;
                }
            }
        }
        if failed.is_none() {
            failed = self.file.flush().err();
        }
        if let Some(e) = failed {
            // what reached the file: not what still waits in its buffer,
            // which is let go (nothing is written after an error)
            let written = done - self.file.buffer().len().min(done);
            let file = std::mem::replace(
                &mut self.file,
                BufWriter::new(Box::new(std::io::sink()) as Box<dyn Write + Send>),
            );
            self.file = BufWriter::new(file.into_parts().0);
            let not = batch.ends.iter().filter(|(end, r)| *r && *end > written);
            self.lost += not.count() as u64 + batch.lost;
            self.why = Some(e.to_string());
        } else if let Some(why) = batch.stop {
            self.lost += batch.lost;
            self.why = Some(why);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Enqueue {
    Queued,
    Sealed,
    Gone,
}

impl Queue {
    /// Hands a job to the writer thread: whether it took it.
    fn send(&self, job: Job) -> Enqueue {
        let mut q = self.jobs.lock();
        let request = matches!(job, Job::Record(_));
        while q.sent.len() >= QUEUED && !q.gone && !(request && q.sealed) {
            self.room.wait(&mut q);
        }
        if request && q.sealed {
            return Enqueue::Sealed;
        }
        if q.gone {
            return Enqueue::Gone;
        }
        let flush = matches!(job, Job::Flush(_));
        q.sent.push(job);
        q.now |= flush;
        if q.idle || flush || q.sent.len() == BATCH_LINES {
            q.idle = false;
            self.work.notify_one();
        }
        Enqueue::Queued
    }

    /// The jobs of the next batch: what is sent within [`FLUSH_EVERY`] of
    /// its first, or until a flush is asked or a batch is full. None once
    /// the writer is dropped and all is taken.
    fn batch(&self) -> Option<Vec<Job>> {
        let mut q = self.jobs.lock();
        while q.sent.is_empty() && !q.closed {
            q.idle = true;
            self.work.wait(&mut q);
        }
        q.idle = false;
        if q.sent.is_empty() {
            return None;
        }
        let until = Instant::now() + FLUSH_EVERY;
        while !q.closed && !q.now && q.sent.len() < BATCH_LINES {
            if self.work.wait_until(&mut q, until).timed_out() {
                break;
            }
        }
        q.now = false;
        let jobs = std::mem::take(&mut q.sent);
        self.room.notify_all();
        Some(jobs)
    }
}

/// Ends the writer thread's part, however it ends: a sender no longer
/// waits for it, and a flush asked of it is answered (as not taken).
/// Requests still queued (the thread having panicked) are counted lost.
struct Gone<'a>(&'a Queue, &'a Mutex<Out>);

impl Drop for Gone<'_> {
    fn drop(&mut self) {
        let mut q = self.0.jobs.lock();
        q.gone = true;
        let left = q
            .sent
            .drain(..)
            .filter(|j| matches!(j, Job::Record(_)))
            .count();
        if left > 0 {
            self.1.lock().lost += left as u64;
        }
        self.0.room.notify_all();
    }
}

/// The writer thread: a batch at a time, until the writer is dropped.
fn write_batches(queue: Arc<Queue>, out: Arc<Mutex<Out>>) {
    let _gone = Gone(&queue, &out);
    let mut batch = Batch::default();
    while let Some(jobs) = queue.batch() {
        for job in jobs {
            match job {
                // the one way a request gets into a run's file, whoever made
                // the record (the recording, a replay, an importer): never
                // unredacted
                Job::Record(r) if r.is_redacted() => batch.add(&r, true),
                Job::Record(r) => batch.add(&r.redacted(), true),
                Job::Log(l) => batch.add(&l, false),
                Job::Vitals(l) => batch.add(&l, false),
                Job::Flush(ack) => {
                    let mut out = out.lock();
                    out.write(&mut batch);
                    let _ = ack.send(out.file.flush());
                }
            }
            if batch.full() {
                out.lock().write(&mut batch);
            }
        }
        out.lock().write(&mut batch);
    }
    let _ = out.lock().file.flush();
}

impl RunWriter {
    /// A run's file made at `path`, its header written: an error names the
    /// file (39.0: "Read-only file system (os error 30)" said none), and a
    /// file made with nothing in it is removed.
    pub fn create(path: &Path, header: &RunHeader) -> std::io::Result<RunWriter> {
        let named =
            |e: std::io::Error| std::io::Error::new(e.kind(), format!("{}: {e}", path.display()));
        let file = reqlog::private::create(path).map_err(named)?;
        // locked before its header says it is incomplete: a `runs` or `show`
        // meanwhile takes a file with that header and no lock for one sonde
        // was stopped in, and finishes it ([`settle`])
        let lock = held(path);
        let mut out = BufWriter::new(Box::new(file) as Box<dyn Write + Send>);
        let begun = serde_json::to_writer(&mut out, header)
            .map_err(std::io::Error::from)
            .and_then(|()| out.write_all(b"\n"))
            .and_then(|()| out.flush());
        if let Err(e) = begun {
            drop(out);
            let _ = std::fs::remove_file(path);
            return Err(named(e));
        }
        let out = Arc::new(Mutex::new(Out {
            file: out,
            lost: 0,
            why: None,
        }));
        let queue = Arc::new(Queue {
            jobs: Mutex::new(Jobs::default()),
            work: Condvar::new(),
            room: Condvar::new(),
        });
        let thread = std::thread::Builder::new()
            .name("sonde-run-writer".into())
            .spawn({
                let (queue, out) = (queue.clone(), out.clone());
                move || write_batches(queue, out)
            })?;
        Ok(RunWriter {
            out,
            queue,
            thread: Some(thread),
            late: Default::default(),
            lock,
        })
    }

    /// The file's lock, held on past the writer: until what ends the
    /// recording has [`finish`]ed it, no other sonde takes it for one that
    /// was stopped ([`settle`]).
    pub fn hold(&self) -> Option<File> {
        self.lock.as_ref().and_then(|f| f.try_clone().ok())
    }

    /// The requests that were not written (a full disk): the run is not
    /// whole ([`RunHeader::incomplete`]).
    pub fn lost(&self) -> u64 {
        let _ = self.flush();
        self.out.lock().lost
    }

    /// Ends the recording's requests: one that finishes after (in flight
    /// past the proxy's grace) is not written, to a file that may be read,
    /// packed and put elsewhere by then, but counted ([`RunWriter::late`]).
    /// The program's output is still written.
    pub fn seal(&self) {
        self.queue.jobs.lock().sealed = true;
        self.queue.room.notify_all();
    }

    /// The requests that finished after [`RunWriter::seal`]: not in the run.
    pub fn late(&self) -> u64 {
        self.late.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// What the recording lost: "N requests not written: <why>", or none.
    /// The program's output that was not written is not counted, but its
    /// error is said when no request was lost. (All sent before it is
    /// written first.)
    pub fn not_written(&self) -> Option<String> {
        let _ = self.flush();
        let out = self.out.lock();
        let why = out.why.as_deref()?;
        Some(match out.lost {
            0 => format!("the program's output was not all written: {why}"),
            1 => format!("1 request not written: {why}"),
            n => format!("{n} requests not written: {why}"),
        })
    }

    /// [`Sink::write`] of a record the caller lets go: not copied.
    pub fn write_owned(&self, record: Record) {
        self.send(Job::Record(Box::new(record)));
    }

    /// Appends a chunk of the program's output.
    pub fn write_log(&self, text: &str) {
        self.write_chunk(LogChunk {
            time: Utc::now(),
            text: text.to_string(),
        });
    }

    /// [`RunWriter::write_log`] of what came at a time of its own.
    pub fn write_chunk(&self, log: LogChunk) {
        self.send(Job::Log(LogLine { log, unheard: None }));
    }

    /// Appends what the program was doing ([`crate::vitals`]).
    pub fn write_vitals(&self, line: crate::vitals::Line) {
        self.send(Job::Vitals(line));
    }

    /// Writes all sent before it, and flushes the file.
    pub fn flush(&self) -> std::io::Result<()> {
        let (ack, flushed) = std::sync::mpsc::sync_channel(1);
        if self.send(Job::Flush(ack))
            && let Ok(done) = flushed.recv()
        {
            return done;
        }
        self.out.lock().file.flush()
    }

    /// Hands a job to the writer thread. One it could not take (it
    /// stopped) is a request not written.
    fn send(&self, job: Job) -> bool {
        let request = matches!(job, Job::Record(_));
        match self.queue.send(job) {
            Enqueue::Queued => true,
            Enqueue::Sealed => {
                self.late.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                false
            }
            Enqueue::Gone => {
                let mut out = self.out.lock();
                out.lost += request as u64;
                out.why
                    .get_or_insert_with(|| "the run's writer stopped".into());
                false
            }
        }
    }
}

impl Drop for RunWriter {
    /// Writes what is left, and waits for it.
    fn drop(&mut self) {
        self.queue.jobs.lock().closed = true;
        self.queue.work.notify_one();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Sink for RunWriter {
    /// The one way a request gets into a run's file, whoever made the
    /// record (the recording, a replay, an importer): never unredacted
    /// (redacted on the writer's thread).
    fn write(&self, record: &Record) {
        self.send(Job::Record(Box::new(record.clone())));
    }

    fn unheard(&self, what: &reqlog::Unheard) {
        self.send(Job::Log(LogLine {
            log: LogChunk {
                time: Utc::now(),
                text: format!(
                    "sonde: the answer to request {} did not reach the program: it was still waiting to be sent {:.1} s later\n",
                    what.id,
                    what.ms / 1000.0
                ),
            },
            unheard: Some(what.clone()),
        }));
    }
}

/// A path for a new run file in `dir` named `<stem>.sonde`, or
/// `<stem>-2.sonde`, `<stem>-3.sonde`… when that one exists: two runs
/// started in the same second do not share a file. The file is made here,
/// empty, with `create_new`, so that no other process takes the name
/// between the choice and the write ([`unreserve`] when nothing comes of it).
pub fn fresh_path(dir: &Path, stem: &str) -> std::path::PathBuf {
    let mut path = dir.join(format!("{stem}.sonde"));
    let mut n = 2;
    loop {
        match reqlog::private::create_new(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                path = dir.join(format!("{stem}-{n}.sonde"));
                n += 1;
            }
            // (no folder, no right to write: the caller's write says why)
            _ => return path,
        }
    }
}

/// Removes a file [`fresh_path`] made when nothing was written to it.
pub fn unreserve(path: &Path) {
    if std::fs::metadata(path).is_ok_and(|m| m.len() == 0) {
        let _ = std::fs::remove_file(path);
    }
}

/// The longest line a run file may hold: a record with the largest
/// bodies kept is a few MiB of JSON; past this it is not a run's line.
pub const MAX_LINE: usize = 32 << 20;

/// The most text a run file may hold once decompressed: a few bytes of
/// gzip can say they are any size. Runs are read as a stream, so this is
/// far above any recorded run (about forty million requests).
pub const MAX_TEXT: u64 = 64 << 30;

/// How much is read at a time.
const CHUNK: usize = 1 << 20;

/// A run file's lines, plain or gzip (a finished run is compressed:
/// [`compress`]), read as a stream: a line at a time or a block of whole
/// lines at a time, never the file whole. A line past [`MAX_LINE`] and a file
/// past [`MAX_TEXT`] are errors, not memory.
pub struct Lines {
    from: Box<dyn Read + Send>,
    buf: Vec<u8>,
    start: usize,
    end: usize,
    done: bool,
    read: u64,
    /// Compressed: a stream that stops short is read up to where it stops.
    gz: bool,
    cut: Option<String>,
}

impl Lines {
    pub fn open(path: &Path) -> std::io::Result<Lines> {
        let mut f = File::open(path)?;
        let mut magic = [0u8; 2];
        let n = f.read(&mut magic)?;
        f.seek(SeekFrom::Start(0))?;
        let gz = n == 2 && magic == [0x1f, 0x8b];
        let from: Box<dyn Read + Send> = if gz {
            Box::new(flate2::read::MultiGzDecoder::new(BufReader::with_capacity(
                1 << 16,
                f,
            )))
        } else {
            Box::new(f)
        };
        Ok(Lines {
            gz,
            ..Lines::of(from)
        })
    }

    /// The lines of any reader (already decompressed).
    pub fn of(from: Box<dyn Read + Send>) -> Lines {
        Lines {
            from,
            buf: vec![0; CHUNK],
            start: 0,
            end: 0,
            done: false,
            read: 0,
            gz: false,
            cut: None,
        }
    }

    /// Why a compressed file's text ended before its end (a partial copy, a
    /// disk that filled while it was written), when it did: what came
    /// before was read, its last line torn as a killed recorder's is.
    pub fn cut(&self) -> Option<&str> {
        self.cut.as_deref()
    }

    /// Reads more into the buffer, making room first. False at the end.
    fn fill(&mut self) -> std::io::Result<bool> {
        if self.done {
            return Ok(false);
        }
        if self.start > 0 {
            self.buf.copy_within(self.start..self.end, 0);
            self.end -= self.start;
            self.start = 0;
        }
        if self.end == self.buf.len() {
            // one line fills the buffer: it may grow, to a point
            if self.buf.len() >= MAX_LINE {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("a line longer than {} MiB: not a run's", MAX_LINE >> 20),
                ));
            }
            self.buf.resize(self.buf.len() * 2, 0);
        }
        let n = loop {
            match self.from.read(&mut self.buf[self.end..]) {
                Ok(n) => break n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) if self.gz => {
                    self.cut = Some(e.to_string());
                    break 0;
                }
                Err(e) => return Err(e),
            }
        };
        self.end += n;
        self.read += n as u64;
        if self.read > MAX_TEXT {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("it holds more than {} GiB", MAX_TEXT >> 30),
            ));
        }
        self.done = n == 0;
        Ok(n > 0)
    }

    /// The next line without its newline; `None` at the end. The last line
    /// need not end with one.
    pub fn line(&mut self) -> std::io::Result<Option<&[u8]>> {
        let mut searched = self.start;
        loop {
            if let Some(i) = self.buf[searched..self.end]
                .iter()
                .position(|&b| b == b'\n')
            {
                let (a, b) = (self.start, searched + i);
                self.start = b + 1;
                return Ok(Some(&self.buf[a..b]));
            }
            let pending = self.end - self.start;
            if !self.fill()? {
                if pending == 0 {
                    return Ok(None);
                }
                let (a, b) = (self.start, self.end);
                self.start = self.end;
                return Ok(Some(&self.buf[a..b]));
            }
            searched = self.start + pending;
        }
    }

    /// The next block of whole lines (about a MiB of them), its last newline
    /// left out; `None` at the end.
    pub fn block(&mut self) -> std::io::Result<Option<&[u8]>> {
        loop {
            // as much as the buffer takes, then cut at the last newline
            while self.end < self.buf.len() || self.start > 0 {
                if !self.fill()? {
                    break;
                }
            }
            let have = &self.buf[self.start..self.end];
            if have.is_empty() {
                return Ok(None);
            }
            if let Some(i) = have.iter().rposition(|&b| b == b'\n') {
                let (a, b) = (self.start, self.start + i);
                self.start = b + 1;
                return Ok(Some(&self.buf[a..b]));
            }
            if self.done {
                let (a, b) = (self.start, self.end);
                self.start = self.end;
                return Ok(Some(&self.buf[a..b]));
            }
            // one line longer than the buffer: grow it (or refuse it)
            self.fill()?;
        }
    }
}

/// Whether a run file is compressed.
pub fn is_compressed(path: &Path) -> bool {
    let mut magic = [0u8; 2];
    File::open(path)
        .and_then(|mut f| f.read_exact(&mut magic))
        .is_ok_and(|_| magic == [0x1f, 0x8b])
}

/// Compresses a finished run in place (gzip; a tenth of its size or
/// less): it stays a `.sonde` file every reader opens. A live run is
/// not compressed: it is still being appended to. A run of the runs
/// folder is counted as it goes by, and its counts kept beside it
/// ([`crate::summary::Counted`]): listing it never reads it again.
pub fn compress(path: &Path) -> std::io::Result<()> {
    finish(path, None)
}

/// A program's time as its run's header keeps it: to a tenth of a
/// millisecond, as every time sonde writes. What `run` says at the
/// program's exit is this, so `show` of the file says the same.
pub fn program_ms(ms: f64) -> f64 {
    (ms * 10.0).round() / 10.0
}

/// The time a run is compared by (`since.change.wallMs`, a program's noise,
/// `run --verdict`, `check`'s `run.wallMs`): the program's from its first
/// request to its exit, where sonde ran it (37.0: from its start, so the
/// first run's interpreter starting cold, a hook compiled for the first
/// time, read 1.4 s slower than the next whatever the change). The time
/// before the first request is the program's own and is in
/// [`RunHeader::program_ms`] still; none for a run sonde did not run.
pub fn compared_ms(header: &RunHeader, records: &[reqlog::Record]) -> Option<f64> {
    let ms = header.program_ms?;
    let before = header.program_start.and_then(|start| {
        let first = records.iter().map(|r| r.time).min()?;
        Some(((first - start).num_microseconds()? as f64 / 1000.0).max(0.0))
    });
    Some(program_ms((ms - before.unwrap_or(0.0)).max(0.0)))
}

/// [`compress`], its header given the program's time (`run`'s, at its
/// exit: [`RunHeader::program_ms`]): the run ended whole.
pub fn finish(path: &Path, program: Option<(DateTime<Utc>, f64)>) -> std::io::Result<()> {
    let ended = program.map(|(start, ms)| Ended {
        start,
        ms,
        exit: None,
    });
    finish_as(path, ended, false)
}

/// What a run's file says of the program that made it, once it ended.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ended {
    pub start: DateTime<Utc>,
    /// How long it ran.
    pub ms: f64,
    pub exit: Option<i32>,
}

/// [`finish`], the run said whole or not ([`RunHeader::incomplete`]: it
/// lost requests, or sonde was stopped as it recorded).
pub fn finish_as(path: &Path, program: Option<Ended>, incomplete: bool) -> std::io::Result<()> {
    if is_compressed(path) {
        return Ok(());
    }
    // (a run written elsewhere, with -o, gets no file beside it)
    let listed = path
        .parent()
        .and_then(|d| d.file_name())
        .is_some_and(|n| n == "runs");
    let mut tally = listed.then(Tally::default);
    let mut src = BufReader::new(File::open(path)?);
    // synced before it replaces the only copy
    reqlog::private::replace_with(path, |out| {
        let mut gz =
            flate2::write::GzEncoder::new(BufWriter::new(out), flate2::Compression::new(6));
        // the header, with the program's time, and whether the run is whole
        let mut first = Vec::new();
        src.read_until(b'\n', &mut first)?;
        let line = match serde_json::from_slice::<RunHeader>(&first) {
            Ok(mut h) if program.is_some() || h.incomplete != incomplete => {
                if let Some(ended) = program {
                    h.program_start = Some(ended.start);
                    h.program_ms = Some(program_ms(ended.ms));
                    h.program_exit = ended.exit;
                }
                h.incomplete = incomplete;
                let mut l = serde_json::to_vec(&h).map_err(std::io::Error::from)?;
                l.push(b'\n');
                l
            }
            _ => first,
        };
        gz.write_all(&line)?;
        if let Some(t) = &mut tally {
            t.feed(&line);
        }
        let mut buf = vec![0u8; 1 << 16];
        loop {
            let n = match src.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            };
            gz.write_all(&buf[..n])?;
            if let Some(t) = &mut tally {
                t.feed(&buf[..n]);
            }
        }
        gz.finish()?.flush()
    })?;
    if let Some((header, counter)) = tally.and_then(Tally::finish) {
        // (the file is ours, just written: its stamp is of what was counted)
        let at = crate::summary::stamp(path);
        crate::summary::keep(path, &counter.finish(at, &header));
    }
    Ok(())
}

/// The lock a recording holds on its file ([`RunWriter::hold`]): shared,
/// so that any number of holders keep it, and none other takes it whole
/// while one lives. Unix only (`flock`): Windows' locks are mandatory, and
/// would keep the app from reading a live run.
fn held(path: &Path) -> Option<File> {
    if !cfg!(unix) {
        return None;
    }
    let f = File::open(path).ok()?;
    f.lock_shared().ok()?;
    Some(f)
}

/// Whether a sonde is still writing the run at `path`: its lock is held
/// ([`RunWriter::hold`]). Where locks are not kept (Windows, a file system
/// without them), a file written to in the last day is taken for one,
/// unless it is compressed: a run is compressed once it is finished
/// ([`settle`] included), so none still being written is.
pub fn live(path: &Path) -> bool {
    if is_compressed(path) {
        return false;
    }
    let recent = || {
        std::fs::metadata(path)
            .and_then(|m| m.modified())
            .is_ok_and(|t| t.elapsed().is_ok_and(|e| e.as_secs() < 24 * 3600))
    };
    if !cfg!(unix) {
        return recent();
    }
    let Ok(f) = File::open(path) else {
        return false;
    };
    match f.try_lock() {
        Ok(()) => false,
        Err(std::fs::TryLockError::WouldBlock) => true,
        Err(std::fs::TryLockError::Error(_)) => recent(),
    }
}

/// Finishes a run that sonde was stopped in as it recorded it (killed: its
/// header still says [`RunHeader::incomplete`], and no sonde writes it
/// now): compressed, as a finished run is, and still said not whole.
/// Whether it was one.
pub fn settle(path: &Path) -> bool {
    if is_compressed(path) || !read_header(path).is_some_and(|h| h.incomplete) || live(path) {
        return false;
    }
    finish_as(path, None, true).is_ok()
}

/// Where a recording for `target` (`run -o FILE`) is written until it ends
/// ([`recording_path`]'s name): `.FILE.<pid>.<n>.recording` beside it.
fn recording_of(target: &Path, name: &str) -> bool {
    let Some(own) = target.file_name().map(|n| n.to_string_lossy()) else {
        return false;
    };
    name.strip_prefix('.')
        .and_then(|n| n.strip_prefix(own.as_ref()))
        .and_then(|n| n.strip_prefix('.'))
        .and_then(|n| n.strip_suffix(".recording"))
        .and_then(|n| n.split_once('.'))
        .is_some_and(|(pid, at)| {
            !pid.is_empty()
                && !at.is_empty()
                && pid.bytes().all(|b| b.is_ascii_digit())
                && at.bytes().all(|b| b.is_ascii_digit())
        })
}

/// A name for the recording of `target` that this process writes until the
/// run ends, beside it: no listing takes it for a run ([`recover`]).
pub fn recording_path(target: &Path) -> std::path::PathBuf {
    let name = target
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "run.sonde".into());
    target.with_file_name(format!(
        ".{name}.{}.{}.recording",
        std::process::id(),
        Utc::now().timestamp_nanos_opt().unwrap_or_default()
    ))
}

/// The recordings for `target` (`run -o FILE`) that sonde was stopped in
/// (killed before it put them at FILE): each finished as not whole
/// ([`settle`]) and put at FILE (`take`: when no file is there), else
/// beside it under a fresh name. One that holds nothing (the disk was
/// full) is removed. Where each is now.
pub fn recover(target: &Path, take: bool) -> Vec<std::path::PathBuf> {
    let dir = match target.parent() {
        Some(d) if !d.as_os_str().is_empty() => d.to_path_buf(),
        _ => std::path::PathBuf::from("."),
    };
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut found: Vec<std::path::PathBuf> = entries
        .flatten()
        .filter(|e| recording_of(target, &e.file_name().to_string_lossy()))
        .map(|e| e.path())
        .filter(|p| !live(p))
        .collect();
    found.sort();
    let mut out = Vec::new();
    for p in found {
        if std::fs::metadata(&p).is_ok_and(|m| m.len() == 0) || read_header(&p).is_none() {
            let _ = std::fs::remove_file(&p);
            continue;
        }
        if !is_compressed(&p) && finish_as(&p, None, true).is_err() {
            continue;
        }
        let to = if take && target.symlink_metadata().is_err() {
            target.to_path_buf()
        } else {
            let stem = target
                .file_stem()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "run".into());
            fresh_path(&dir, &stem)
        };
        if std::fs::rename(&p, &to).is_ok() {
            // a new run at that path: nothing the index kept of a file
            // there before (its exit, its title) is this one's (39.0: one
            // that failed, deleted, lent its exit to the run recovered)
            crate::index::forget(&to);
            out.push(to);
        }
    }
    out
}

/// A run's bytes going by, cut into lines and counted.
#[derive(Default)]
struct Tally {
    line: Vec<u8>,
    header: Option<RunHeader>,
    counter: crate::summary::Counter,
    /// Not a run (no header, or a line past any record's length): not counted.
    not: bool,
    lines: usize,
}

impl Tally {
    fn feed(&mut self, mut bytes: &[u8]) {
        while !self.not && !bytes.is_empty() {
            match bytes.iter().position(|&b| b == b'\n') {
                Some(i) => {
                    if self.line.is_empty() {
                        self.take(&bytes[..i]);
                    } else {
                        self.line.extend_from_slice(&bytes[..i]);
                        let line = std::mem::take(&mut self.line);
                        self.take(&line);
                    }
                    bytes = &bytes[i + 1..];
                }
                None => {
                    self.line.extend_from_slice(bytes);
                    self.not = self.line.len() > MAX_LINE;
                    return;
                }
            }
        }
    }

    fn take(&mut self, line: &[u8]) {
        self.lines += 1;
        if self.lines == 1 {
            self.header = serde_json::from_slice(line).ok();
            self.not = self.header.is_none();
        } else {
            self.counter.line(line);
        }
    }

    fn finish(mut self) -> Option<(RunHeader, crate::summary::Counter)> {
        if !self.line.is_empty() && !self.not {
            let line = std::mem::take(&mut self.line);
            self.take(&line);
        }
        (!self.not).then_some(())?;
        Some((self.header?, self.counter))
    }
}

/// A run read back.
#[derive(Debug, Clone)]
pub struct RunFile {
    pub header: RunHeader,
    /// In the order they were sent ([`in_send_order`]).
    pub records: Vec<Record>,
    /// The recorded program's output, when sonde ran it in a terminal.
    pub logs: Vec<LogChunk>,
    /// What the program was doing, when sonde ran it ([`crate::vitals`]).
    pub vitals: crate::vitals::Vitals,
    /// Its file repeats ids (two recordings joined): each record's id is its
    /// place in the file, from 1, not the file's ([`crate::share::each_record`]).
    pub afresh: bool,
}

/// Where a growing (uncompressed) run file's complete lines end: what
/// [`RunFile::read_more`] starts from next time. Looked for from the end,
/// a MiB at a time: a last line longer than that (up to [`MAX_LINE`]) is
/// gone back over whole, never cut (before 35.0 its middle was taken for
/// a line's start).
pub fn complete_len(path: &Path) -> std::io::Result<u64> {
    const BACK: u64 = 1 << 20;
    let mut f = std::fs::File::open(path)?;
    let mut end = f.metadata()?.len();
    let mut tail = Vec::with_capacity(BACK as usize);
    while end > 0 {
        let from = end.saturating_sub(BACK);
        f.seek(SeekFrom::Start(from))?;
        tail.clear();
        (&mut f).take(end - from).read_to_end(&mut tail)?;
        if let Some(i) = tail.iter().rposition(|&b| b == b'\n') {
            return Ok(from + i as u64 + 1);
        }
        end = from;
    }
    Ok(0)
}

impl RunFile {
    /// Appends what a live recording wrote after `from` (a byte offset at a
    /// line's start, from [`complete_len`] or an earlier call): its complete
    /// lines only, and of those only what is newer than what the run
    /// holds, so `from` may lag behind it. Returns where the next call
    /// starts. Not for compressed files.
    pub fn read_more(&mut self, path: &Path, from: u64) -> std::io::Result<u64> {
        self.read_on(path, from, None)
    }

    /// [`RunFile::read_more`] for a run read lean: what it appends is kept
    /// as the whole file read lean keeps it, a call id taken out while its
    /// call has one attempt and put back on both once a second arrives,
    /// however far apart they were appended.
    pub fn read_more_lean(
        &mut self,
        path: &Path,
        from: u64,
        calls: &mut Calls,
    ) -> std::io::Result<u64> {
        self.read_on(path, from, Some(calls))
    }

    fn read_on(
        &mut self,
        path: &Path,
        from: u64,
        mut calls: Option<&mut Calls>,
    ) -> std::io::Result<u64> {
        const READ_CHUNK_MAX: u64 = 64 * 1024 * 1024;
        let mut f = std::fs::File::open(path)?;
        f.seek(SeekFrom::Start(from))?;
        let mut buf = Vec::new();
        f.take(READ_CHUNK_MAX).read_to_end(&mut buf)?;
        let Some(end) = buf.iter().rposition(|&b| b == b'\n') else {
            return Ok(from);
        };
        // concurrent requests are written as they finish, not in id order: a
        // record a little older than the newest may still arrive
        const WINDOW: u64 = 4096;
        let last_id = self.records.iter().map(|r| r.id).max().unwrap_or(0);
        let floor = last_id.saturating_sub(WINDOW);
        // (all of them: in the order they were sent, a long request's
        // record is anywhere)
        let recent: std::collections::HashSet<u64> = self
            .records
            .iter()
            .map(|r| r.id)
            .filter(|id| *id > floor)
            .collect();
        let last_log = self.logs.last().map(|l| l.time);
        for line in buf[..end].split(|&b| b == b'\n') {
            let l = String::from_utf8_lossy(line);
            let l = l.trim_end_matches('\r');
            if l.trim().is_empty() {
                continue;
            }
            if l.starts_with("{\"log\":") {
                if let Ok(x) = serde_json::from_str::<LogLine>(l)
                    && last_log.is_none_or(|t| x.log.time > t)
                {
                    if let Some(u) = &x.unheard
                        && let Some(r) = self.records.iter_mut().find(|r| r.id == u.id)
                        && r.rare().transport_error.is_none()
                    {
                        u.mark(r);
                    }
                    self.logs.push(x.log);
                }
            } else if crate::vitals::Line::is(l.as_bytes()) {
                // (`from` may lag: what is held already is not added again)
                if let Ok(x) = serde_json::from_str::<crate::vitals::Line>(l) {
                    self.vitals.add(x);
                }
            } else if let Ok(mut r) = serde_json::from_str::<Record>(l)
                && r.id > floor
                && !recent.contains(&r.id)
            {
                if let Some(calls) = calls.as_deref_mut() {
                    let tag = content_tag(&r);
                    // (which writes were of what a key held is known once the
                    // finished run is read whole)
                    if let Some(n) = crate::moved::length_of(&r) {
                        crate::moved::mark_left(&mut r, n);
                    }
                    let said = crate::moved::said_of(&r);
                    crate::moved::mark_said(&mut r, said);
                    lean(&mut r);
                    calls.contents.add(&mut self.records, &mut r, tag);
                    if let Some(h) = take_call(&mut r) {
                        calls.add(&mut self.records, &mut r, h);
                    }
                }
                self.records.push(r);
            }
        }
        in_send_order(&mut self.records);
        self.vitals.settle();
        self.vitals.name_callers(&mut self.records);
        Ok(from + end as u64 + 1)
    }

    /// Reads a run file, its records in the order they were sent
    /// ([`in_send_order`]). A torn last line (the recorder was killed) is
    /// skipped; any other bad line is an error.
    pub fn open(path: &Path) -> Result<RunFile, String> {
        RunFile::read(path, Keep::All)
    }

    /// [`RunFile::open`] for reading what the run amounts to (its
    /// operations, findings, time, cost): what no analysis reads of a record
    /// is not kept ([`Keep::Analysis`]), which is most of its size, nor the
    /// program's output (`logs` is empty). Not for showing a request whole,
    /// replaying it or writing it out.
    pub fn open_lean(path: &Path) -> Result<RunFile, String> {
        RunFile::read(path, Keep::Analysis)
    }

    /// [`RunFile::open_lean`], with the program's output: for what shows
    /// its lines beside the analysis (a shared page, the app's run).
    pub fn open_lean_with_logs(path: &Path) -> Result<RunFile, String> {
        RunFile::read(path, Keep::AnalysisAndLogs)
    }

    /// Reads a run file as a stream: the file is never held as text, its
    /// lines are parsed as they are decompressed, on the cores there are.
    pub fn read(path: &Path, keep: Keep) -> Result<RunFile, String> {
        RunFile::read_said(path, keep)
            .map(|r| r.run)
            .map_err(|e| e.to_string())
    }

    /// [`RunFile::read`], saying what it could not read: a file that is no
    /// run apart from one that could not be read at all, and a
    /// compressed file cut short (read up to its cut) apart from a whole one.
    pub fn read_said(path: &Path, keep: Keep) -> Result<Opened, ReadError> {
        RunFile::read_kept(path, keep, false).map(|(o, _)| o)
    }

    /// [`RunFile::read_said`], with the call ids a lean read took out when
    /// `live` (a growing run reads on from them): held only then, a map of
    /// a record each.
    fn read_kept(path: &Path, keep: Keep, live: bool) -> Result<(Opened, Calls), ReadError> {
        let io = |e: std::io::Error| match e.kind() {
            std::io::ErrorKind::InvalidData => ReadError::Bad(e.to_string()),
            _ => ReadError::Io(format!("{}: {e}", path.display())),
        };
        let mut lines = Lines::open(path).map_err(io)?;
        let first = lines
            .line()
            .map_err(io)?
            .map(|l| String::from_utf8_lossy(l).into_owned());
        let Some(first) = first else {
            // (compressed text that cannot be read from its first byte: 51.0,
            // it was called empty)
            return Err(ReadError::Bad(match lines.cut() {
                Some(_) => "not a sonde run (the file is damaged)".into(),
                None => "empty run file".into(),
            }));
        };
        let header: RunHeader = serde_json::from_str(first.trim_end_matches('\r'))
            // (the parser's words and place said nothing a reader could use: 39.0)
            .map_err(|_| ReadError::Bad("not a sonde run (the file is damaged)".into()))?;
        header.readable().map_err(ReadError::Bad)?;
        let small = std::fs::metadata(path).is_ok_and(|m| m.len() < 256 * 1024);
        let workers = if small {
            1
        } else {
            std::thread::available_parallelism().map_or(1, |n| n.get().min(8))
        };
        let mut all = Gathered::default();
        let cut = if workers == 1 {
            while let Some(b) = lines.block().map_err(io)? {
                all.add(parse_block(b, keep)).map_err(ReadError::Bad)?;
            }
            lines.cut().map(String::from)
        } else {
            read_blocks(lines, keep, workers, &mut all)?
        };
        let Gathered {
            mut records,
            logs,
            calls,
            tags,
            held,
            mut vitals,
            ..
        } = all;
        // (no room past the last: a million records are 120 MiB)
        records.shrink_to_fit();
        // ids name records everywhere (operations, findings, the inspector): a
        // file joined from two recordings repeats them, so number them afresh,
        // in the file's order
        let afresh = !records.is_sorted_by(|a, b| a.id < b.id) && {
            let mut seen = std::collections::HashSet::with_capacity(records.len());
            !records.iter().all(|r| seen.insert(r.id))
        };
        if afresh {
            for (i, r) in records.iter_mut().enumerate() {
                r.id = i as u64 + 1;
            }
        }
        let mut calls = paired(&mut records, calls, live);
        let lean = keep.lean();
        crate::at_once::parts! { records.len();
            contents = contents_of(&records, tags.concat(), live);
            moved = lean.then(|| crate::moved::marks(&records, held));
        }
        calls.contents = contents.mark(&mut records);
        crate::moved::put(&mut records, moved.unwrap_or_default());
        in_send_order(&mut records);
        vitals.settle();
        vitals.name_callers(&mut records);
        let cut = cut.map(|why| {
            format!(
                "its compressed text stops short ({why}): read up to there, {} requests",
                records.len()
            )
        });
        Ok((
            Opened {
                run: RunFile {
                    header,
                    records,
                    logs,
                    vitals,
                    afresh,
                },
                cut,
            },
            calls,
        ))
    }

    /// [`RunFile::open_lean_with_logs`] for a recording that grows: with
    /// the call ids its lean records left empty, for [`RunFile::read_more_lean`].
    pub fn open_lean_live(path: &Path) -> Result<(RunFile, Calls), String> {
        RunFile::read_kept(path, Keep::AnalysisAndLogs, true)
            .map(|(o, calls)| (o.run, calls))
            .map_err(|e| e.to_string())
    }
}

/// The call ids a lean run took out of its records ([`take_call`]), by
/// their hash: the id (and last-seen index) of the record that had it while
/// it is its call's only attempt, none once a second put it back.
#[derive(Default, Debug)]
pub struct Calls {
    seen: std::collections::HashMap<u64, Option<(u64, usize)>>,
    contents: Contents,
}

/// A call's id where a lean read puts it back: its hash, the same on each
/// of its attempts (an id is only ever compared), with no id's text held.
fn call_of(hash: u64) -> String {
    format!("{hash:016x}")
}

/// The calls a lean read took out (the hash of each record's id, in
/// the records' order, block by block; 0 for none): put back where two or
/// more records share one. One sort of the hashes alone finds those, so
/// a million records cost 8 bytes each, not a map. With `live`, what
/// [`RunFile::read_more_lean`] reads on from.
fn paired(records: &mut [Record], calls: Vec<Vec<u64>>, live: bool) -> Calls {
    let mut sorted: Vec<u64> = Vec::with_capacity(calls.iter().map(|b| b.len()).sum());
    sorted.extend(calls.iter().flatten().filter(|&&h| h != 0));
    sorted.sort_unstable();
    let twice: std::collections::HashSet<u64> = sorted
        .chunk_by(|a, b| a == b)
        .filter(|same| same.len() > 1)
        .map(|same| same[0])
        .collect();
    drop(sorted);
    let mut out = Calls::default();
    for (idx, (r, &h)) in records.iter_mut().zip(calls.iter().flatten()).enumerate() {
        if h == 0 {
            continue;
        }
        let paired = twice.contains(&h);
        if paired {
            put_call(r, &call_of(h));
        }
        if live {
            // (by record id, with index hint: places may change when sorted)
            out.seen.insert(h, (!paired).then_some((r.id, idx)));
        }
    }
    out
}

fn call_hash(id: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    id.hash(&mut h);
    // (never 0: that is none taken)
    h.finish().max(1)
}

impl Calls {
    /// `r`'s call id `id`, taken out: put back on it, and on the record
    /// among `before` that had it alone, when it is its call's second.
    fn add(&mut self, before: &mut [Record], r: &mut Record, hash: u64) {
        let id = &call_of(hash);
        match self.seen.entry(hash) {
            std::collections::hash_map::Entry::Vacant(v) => {
                v.insert(Some((r.id, before.len())));
            }
            std::collections::hash_map::Entry::Occupied(mut o) => {
                if let Some((first, hint)) = o.get_mut().take() {
                    if let Some(f) = before.get_mut(hint).filter(|f| f.id == first) {
                        put_call(f, id);
                    } else if let Some(f) = before.iter_mut().find(|f| f.id == first) {
                        put_call(f, id);
                    }
                }
                put_call(r, id);
            }
        }
    }
}

/// A run read whole, made lean as [`RunFile::open_lean`] reads it: for
/// a growing run that grew large while it was read whole.
pub fn lean_all(run: &mut RunFile) -> Calls {
    let mut calls = Calls::default();
    let mut records = std::mem::take(&mut run.records);
    crate::moved::mark_of(&mut records);
    for i in 0..records.len() {
        let (before, rest) = records.split_at_mut(i);
        let r = &mut rest[0];
        let tag = content_tag(r);
        lean(r);
        calls.contents.add(before, r, tag);
        if let Some(h) = take_call(r) {
            calls.add(before, r, h);
        }
    }
    run.records = records;
    calls
}

/// Puts records in the order they were sent: by time (when each was
/// sent), then id. A run file holds them as they finished (the proxy numbers
/// and writes each when its answer is in); every analysis reads them as sent.
pub fn in_send_order(records: &mut [Record]) {
    if !records.is_sorted_by_key(|r| (r.time, r.id)) {
        records.sort_by_key(|r| (r.time, r.id));
    }
}

/// A run read, and what of its file was not.
pub struct Opened {
    pub run: RunFile,
    /// The file is compressed and its text stops short of its end: what is
    /// read is what came before (said, not refused, as a torn last line is).
    pub cut: Option<String>,
}

/// Why a run file was not read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadError {
    /// It could not be read (not there, not allowed, a disk's error).
    Io(String),
    /// It was read, and it is not a run: no header, a line no record
    /// could be in the middle of it, a newer format.
    Bad(String),
}

impl std::fmt::Display for ReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ReadError::Io(e) | ReadError::Bad(e) => f.write_str(e),
        }
    }
}

impl std::error::Error for ReadError {}

/// What of each record a reading keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keep {
    /// Everything the file has.
    All,
    /// What the analyses read: the URL (the bucket, key and query are kept
    /// apart), the endpoint and region (the header has them), the store's
    /// request and host ids and the headers no analysis reads
    /// ([`read_by_analysis`]) are dropped, and the program's output (no
    /// analysis reads it, and a talkative program's is most of its run).
    Analysis,
    /// [`Keep::Analysis`], and the program's output: asked for by what
    /// shows it.
    AnalysisAndLogs,
}

impl Keep {
    /// Whether records are kept as an analysis reads them.
    fn lean(self) -> bool {
        self != Keep::All
    }
}

/// Whether an analysis reads a header (an operation, a finding, a signal,
/// the code that sent it, `show --requests`' conditions): what
/// [`Keep::Analysis`] keeps of a record's headers. Every other header is
/// let go, whatever it is: signing, ids, lengths and ETags the record has as
/// fields or no finding looks at, and checksums and metadata no list could
/// foresee.
pub fn read_by_analysis(name: &str) -> bool {
    const READ: &[&str] = &[
        "user-agent",
        "range",
        "content-range",
        "traceparent",
        "x-amz-version-id",
        "x-amz-delete-marker",
        "x-amz-rename-source",
        // where an object was stored: the class asked for, or named back
        "x-amz-storage-class",
        // the tags an object was stored with, which a later set takes the place of
        "x-amz-tagging",
        // the wait a throttling answer asked for, which a trial holds a retry to
        "x-amz-retry-after",
        "retry-after",
        // which call and attempt (D-387): what pairs a retry, as the app reads it
        CALL_HEADER,
        "amz-sdk-request",
    ];
    let has = |p: &str| {
        name.get(..p.len())
            .is_some_and(|n| n.eq_ignore_ascii_case(p))
    };
    READ.iter().any(|n| name.eq_ignore_ascii_case(n))
        || has("if-")
        || has("x-sonde-")
        || has("x-amz-copy-source")
}

/// The SDK's id of one call, the same on each of its attempts.
const CALL_HEADER: &str = "amz-sdk-invocation-id";

/// A lean record's call id, taken out: one of its own each, it would keep
/// the record from sharing its lists (D-228), and in a list of its own
/// anyway (a ranged read's) it is held for nothing; its hash is returned.
/// [`paired`] puts it back ([`call_of`]) where a second attempt of the
/// call is read; a call of one attempt keeps its number without an id,
/// numbered and linked to nothing, as the whole file reads it.
fn take_call(r: &mut Record) -> Option<u64> {
    let i = r
        .request_headers()
        .iter()
        .position(|h| h.name.eq_ignore_ascii_case(CALL_HEADER) && !h.value.trim().is_empty())?;
    let hash = call_hash(&r.request_headers()[i].value);
    r.lists_mut().request_headers.remove(i);
    r.share_lists();
    Some(hash)
}

/// [`take_call`] undone (its id the call's own or [`call_of`]).
fn put_call(r: &mut Record, id: &str) {
    r.lists_mut()
        .request_headers
        .push(reqlog::Header::new(CALL_HEADER, id));
}

/// The response header a lean record carries in its ETag's place, only where
/// the object's reads did not all say one ETag: which content the read got
/// ([`content_of`]). Never written to a run's file.
pub const CONTENT_HEADER: &str = "x-sonde-content";

/// Which content of its object a read got, where the run tells: its ETag, or
/// what a lean reading keeps of it. Two reads of one object that say two got
/// two contents; one that says none cannot be told.
pub fn content_of(r: &Record) -> Option<&str> {
    let said = |name: &str| crate::episode::response_header(r, name);
    said(CONTENT_HEADER).or_else(|| said("etag"))
}

/// Whether what a record's ETag says is of the object it read, or wrote
/// whole (46.2: which version a read got).
fn reads_content(r: &Record) -> bool {
    (matches!(r.method.as_str(), "GET" | "HEAD") || r.kind == "PutObject")
        && r.key.is_some()
        && r.status.is_some_and(|s| (200..300).contains(&s))
}

/// An ETag as a number (never 0: that is none said).
fn tag_of(etag: &str) -> u32 {
    (call_hash(etag) as u32).max(1)
}

fn content_tag(r: &Record) -> u32 {
    match crate::episode::response_header(r, "etag") {
        Some(v) if reads_content(r) => tag_of(v),
        _ => 0,
    }
}

/// Marks `r` as a read of its object's `nth` content: a number within the
/// object, not the ETag's own, so that reads of many objects hold the same.
fn mark_content(r: &mut Record, nth: u32) {
    r.lists_mut()
        .response_headers
        .push(reqlog::Header::new(CONTENT_HEADER, nth.to_string()));
    // (reads of one content hold their lists together, D-228)
    r.share_lists();
}

/// The object a read is of: its bucket, its key and the version it names.
fn object_hash(r: &Record) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let version = r.query().iter().find(|(k, _)| k == "versionId");
    (
        r.bucket.as_deref(),
        r.key.as_deref(),
        version.map(|(_, v)| v.as_str()),
    )
        .hash(&mut h);
    h.finish()
}

/// An object's contents, by [`tag_of`], in the order first read.
#[derive(Debug)]
struct Said {
    first: u32,
    /// Each one's number, once there were two.
    all: Option<std::collections::HashMap<u32, u32>>,
}

impl Said {
    fn of(first: u32) -> Said {
        Said { first, all: None }
    }

    /// The number of the content `tag`, and whether it is the object's
    /// second: none while the object has had but one.
    fn nth(&mut self, tag: u32) -> Option<(u32, bool)> {
        if self.all.is_none() && tag == self.first {
            return None;
        }
        let second = self.all.is_none();
        let first = self.first;
        let all = self.all.get_or_insert_with(|| [(first, 1)].into());
        let next = all.len() as u32 + 1;
        Some((*all.entry(tag).or_insert(next), second))
    }
}

/// What tells a growing run's reads of an object apart as they come: once an
/// object has had two contents its reads are marked, those before too.
#[derive(Debug, Default)]
struct Contents(std::collections::HashMap<u64, Said>);

impl Contents {
    fn add(&mut self, before: &mut [Record], r: &mut Record, tag: u32) {
        if tag == 0 {
            return;
        }
        let object = object_hash(r);
        let said = self.0.entry(object).or_insert_with(|| Said::of(tag));
        let Some((nth, second)) = said.nth(tag) else {
            return;
        };
        if second {
            for was in before.iter_mut() {
                if was.key == r.key && reads_content(was) && object_hash(was) == object {
                    mark_content(was, 1);
                }
            }
        }
        mark_content(r, nth);
    }
}

/// Marks the reads of each object whose reads said more than one ETag with
/// which one each said ([`CONTENT_HEADER`]): the ETags kept, no two objects'
/// reads would share their headers (D-228). `tags`: each record's [`tag_of`], in
/// blocks. One sort of the reads' places, four bytes each.
fn contents_of(records: &[Record], tags: Vec<u32>, live: bool) -> ContentsOf {
    let mut out = Contents::default();
    // (half of each object's hash, and its names where two are alike)
    let mut reads: Vec<(u32, u32)> = (0..tags.len() as u32)
        .filter(|i| tags[*i as usize] != 0)
        .map(|i| (object_hash(&records[i as usize]) as u32, i))
        .collect();
    let object = |i: &u32| {
        let r = &records[*i as usize];
        let version = r.query().iter().find(|(k, _)| k == "versionId");
        (
            r.key.as_deref(),
            r.bucket.as_deref(),
            version.map(|(_, v)| v.as_str()),
        )
    };
    reads.sort_unstable_by(|a, b| {
        (a.0.cmp(&b.0))
            .then_with(|| object(&a.1).cmp(&object(&b.1)))
            .then(a.1.cmp(&b.1))
    });
    // (each read's own number written over its tag: 0 for an object of one)
    let mut nth = tags;
    for of in reads.chunk_by(|a, b| a.0 == b.0 && object(&a.1) == object(&b.1)) {
        let first = nth[of[0].1 as usize];
        let differ = of.iter().any(|(_, i)| nth[*i as usize] != first);
        let mut said = Said::of(first);
        for (_, i) in of {
            let at = &mut nth[*i as usize];
            *at = if differ {
                said.nth(*at).map_or(1, |(n, _)| n)
            } else {
                0
            };
        }
        if live {
            out.0.insert(object_hash(&records[of[0].1 as usize]), said);
        }
    }
    ContentsOf { nth, out }
}

/// Each read's content among its object's, by its place ([`contents_of`]):
/// told while the records are only looked at, then written on them.
struct ContentsOf {
    nth: Vec<u32>,
    out: Contents,
}

impl ContentsOf {
    fn mark(self, records: &mut [Record]) -> Contents {
        for (r, n) in records.iter_mut().zip(self.nth).filter(|(_, n)| *n != 0) {
            mark_content(r, n);
        }
        self.out
    }
}

/// [`contents_of`] of a run read whole, before its ETags go (a page that
/// is handed on).
pub(crate) fn mark_contents_of(records: &mut [Record]) {
    let tags = records.iter().map(content_tag).collect();
    contents_of(records, tags, false).mark(records);
}

/// A record as [`Keep::Analysis`] keeps it.
pub fn lean(r: &mut Record) {
    r.lean(&read_by_analysis);
    lean_read(r);
}

/// A read's version id is the version it read, one of its own each: kept,
/// no two reads would share their headers. Only a write's says what a run
/// leaves ([`crate::stored`]).
fn lean_read(r: &mut Record) {
    let version = |n: &str| n.eq_ignore_ascii_case("x-amz-version-id");
    if matches!(r.method.as_str(), "GET" | "HEAD")
        && r.response_headers().iter().any(|h| version(&h.name))
    {
        r.lean(&|n| read_by_analysis(n) && !version(n));
    }
}

/// A block of a run's lines, read.
struct Block {
    records: Vec<Record>,
    /// The hash of each record's call id [`take_call`] took, by its
    /// place (0: none taken).
    calls: Vec<u64>,
    /// Each record's [`tag_of`], by its place (0: it said none).
    tags: Vec<u32>,
    /// … and [`crate::moved::tag`], of a read or a write that says what its key holds.
    held: Vec<u64>,
    logs: Vec<LogChunk>,
    /// Answers the program did not take, of requests here or before.
    unheard: Vec<reqlog::Unheard>,
    vitals: Vec<crate::vitals::Line>,
    /// How many lines it had, and the first that could not be read (its
    /// place in the block, and why): the lines after it are not read.
    lines: usize,
    bad: Option<(usize, String)>,
}

fn parse_block(bytes: &[u8], keep: Keep) -> Block {
    let mut out = Block {
        records: Vec::new(),
        calls: Vec::new(),
        tags: Vec::new(),
        unheard: Vec::new(),
        held: Vec::new(),
        logs: Vec::new(),
        vitals: Vec::new(),
        lines: 0,
        bad: None,
    };
    for (i, raw) in bytes.split(|&b| b == b'\n').enumerate() {
        out.lines = i + 1;
        if out.bad.is_some() {
            continue;
        }
        // bytes, not text: a line torn mid-character is still a torn line
        let text;
        let l = match std::str::from_utf8(raw) {
            Ok(l) => l,
            Err(_) => {
                text = String::from_utf8_lossy(raw);
                &*text
            }
        };
        let l = l.trim_end_matches('\r');
        if l.trim().is_empty() {
            continue;
        }
        if l.starts_with("{\"log\":") {
            match serde_json::from_str::<LogLine>(l) {
                // read either way (a line that is none is not a run's), kept when asked for
                Ok(x) => {
                    out.unheard.extend(x.unheard);
                    if keep != Keep::Analysis {
                        out.logs.push(x.log);
                    }
                }
                Err(e) => out.bad = Some((i, e.to_string())),
            }
            continue;
        }
        if crate::vitals::Line::is(l.as_bytes()) {
            match serde_json::from_str(l) {
                Ok(x) => out.vitals.push(x),
                Err(e) => out.bad = Some((i, e.to_string())),
            }
            continue;
        }
        // a lean read's call id is never made: one of its own each, it is
        // hashed from the line and the record holds none ([`take_call`])
        // (nor its ETag: what differs of it is marked, [`contents_of`])
        let (mut call, mut tag, mut held, mut length) = (0, 0, 0, None);
        let mut said = 0;
        let read = if keep.lean() {
            let lean = |n: &str| read_by_analysis(n) && !n.eq_ignore_ascii_case(CALL_HEADER);
            Record::from_line_seen(l, &lean, &mut |n, v| {
                if n.eq_ignore_ascii_case(CALL_HEADER) && !v.trim().is_empty() {
                    call = call_hash(v);
                }
                if n.eq_ignore_ascii_case("etag") {
                    tag = tag_of(v);
                    held = crate::moved::tag(v);
                }
                said |= crate::moved::said_by(n, v);
                if n.eq_ignore_ascii_case("content-length") {
                    length = v.trim().parse().ok();
                }
            })
        } else {
            Record::from_line(l, None)
        };
        match read {
            Ok(mut r) => {
                if keep.lean() {
                    lean_read(&mut r);
                    out.calls.push(call);
                    out.tags.push(if reads_content(&r) { tag } else { 0 });
                    out.held
                        .push(if crate::moved::says_tag(&r) { held } else { 0 });
                    if let Some(n) = length {
                        crate::moved::mark_left(&mut r, n);
                    }
                    crate::moved::mark_said(&mut r, said);
                }
                out.records.push(r)
            }
            Err(e) => out.bad = Some((i, e.to_string())),
        }
    }
    out.records.shrink_to_fit();
    out.calls.shrink_to_fit();
    out.tags.shrink_to_fit();
    // (of a store that says no ETag: nothing to hold)
    if out.held.iter().all(|t| *t == 0) {
        out.held = Vec::new();
    }
    out.held.shrink_to_fit();
    out
}

/// A run's blocks put together, in the file's order.
#[derive(Default)]
struct Gathered {
    records: Vec<Record>,
    logs: Vec<LogChunk>,
    vitals: crate::vitals::Vitals,
    /// Each key read so far, once: the records that name it share it (a
    /// key a thousand characters long, read a thousand times, is held once).
    keys: std::collections::HashSet<reqlog::Text>,
    /// Lines read so far, and a bad last line of the block before: a torn
    /// last line of the file is the recorder killed mid-write, a bad line
    /// anywhere else is not a run.
    lines: usize,
    torn: Option<String>,
    /// Each block's [`Block::calls`], in order (one list each, never
    /// grown by copying).
    calls: Vec<Vec<u64>>,
    /// Each block's [`Block::tags`], likewise.
    tags: Vec<Vec<u32>>,
    /// … and [`Block::held`], by the place of each block's first record;
    /// none of a block that has none.
    held: Vec<(usize, Vec<u64>)>,
}

impl Gathered {
    fn add(&mut self, b: Block) -> Result<(), String> {
        if let Some(e) = self.torn.take() {
            return Err(e);
        }
        if let Some((at, e)) = b.bad {
            // (the header is line 1)
            let e = format!("line {}: {e}", self.lines + at + 2);
            if at + 1 < b.lines {
                return Err(e);
            }
            self.torn = Some(e);
        }
        self.lines += b.lines;
        let base = self.records.len();
        for mut r in b.records {
            if let Some(k) = &mut r.key {
                match self.keys.get(k.as_str()) {
                    Some(same) => *k = same.clone(),
                    None => {
                        self.keys.insert(k.clone());
                    }
                }
            }
            self.records.push(r);
        }
        // (a lean read's: one a record, in the records' order)
        if !b.calls.is_empty() {
            debug_assert_eq!(b.calls.len(), self.records.len() - base);
            // (copied: what a parsing thread allocated goes back to that
            // thread's next block, and what is let go here to what comes
            // after the reading; 20 MB at a million)
            self.calls.push(b.calls.clone());
            self.tags.push(b.tags.clone());
            if !b.held.is_empty() {
                self.held.push((base, b.held.clone()));
            }
        }
        for u in &b.unheard {
            if let Some(r) = self.records.iter_mut().rev().find(|r| r.id == u.id) {
                u.mark(r);
            }
        }
        self.logs.extend(b.logs);
        for l in b.vitals {
            self.vitals.add(l);
        }
        Ok(())
    }
}

/// Reads a run's blocks on `workers` threads while another
/// decompresses, and gathers them here in the file's order.
fn read_blocks(
    mut lines: Lines,
    keep: Keep,
    workers: usize,
    all: &mut Gathered,
) -> Result<Option<String>, ReadError> {
    use std::sync::mpsc;
    sonde_heap::give_back();
    // so many blocks are held at once, from their reading to their gathering,
    // however long one of them takes: what a thread let go of is kept for it
    // by the allocator, and is no use to what comes after the reading (47.0:
    // 20 MB at a million, and more of it on a busy machine)
    let (more, turns) = mpsc::channel::<()>();
    for _ in 0..workers + 2 {
        let _ = more.send(());
    }
    let (work, jobs) = mpsc::sync_channel::<(usize, Vec<u8>)>(1);
    // the workers hold the jobs' end between them: when they are gone the
    // reader's next block has nowhere to go, and it stops
    let jobs = std::sync::Arc::new(std::sync::Mutex::new(jobs));
    let (done, results) = mpsc::sync_channel::<(usize, Block)>(1);
    std::thread::scope(|s| {
        for _ in 0..workers {
            let done = done.clone();
            let jobs = jobs.clone();
            s.spawn(move || {
                loop {
                    let job = jobs.lock().unwrap_or_else(|e| e.into_inner()).recv();
                    let Ok((seq, bytes)) = job else { break };
                    if done.send((seq, parse_block(&bytes, keep))).is_err() {
                        break;
                    }
                }
            });
        }
        drop(done);
        drop(jobs);
        let reader = s.spawn(move || {
            let mut seq = 0;
            loop {
                // (none once the gathering has stopped)
                if turns.recv().is_err() {
                    return Ok(None);
                }
                match lines.block() {
                    Ok(Some(b)) => {
                        if work.send((seq, b.to_vec())).is_err() {
                            return Ok(None);
                        }
                        seq += 1;
                    }
                    Ok(None) => return Ok(lines.cut().map(String::from)),
                    Err(e) => return Err(e),
                }
            }
        });
        // blocks come back in any order: each waits for those before it
        let mut waiting: std::collections::BTreeMap<usize, Block> = Default::default();
        let mut next = 0;
        let mut gathered = Ok(());
        for (seq, block) in results {
            waiting.insert(seq, block);
            while let Some(b) = waiting.remove(&next) {
                next += 1;
                if gathered.is_ok() {
                    gathered = all.add(b);
                }
                let _ = more.send(());
            }
            if gathered.is_err() {
                // stop reading: dropping the results ends the workers, and
                // they the reader
                break;
            }
        }
        drop(more);
        let read = reader
            .join()
            .unwrap_or_else(|_| Err(std::io::Error::other("reading failed")));
        // a line no record could be names its place; failing that, the read
        gathered.map_err(ReadError::Bad)?;
        read.map_err(|e| match e.kind() {
            std::io::ErrorKind::InvalidData => ReadError::Bad(e.to_string()),
            _ => ReadError::Io(e.to_string()),
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 35.1: an endpoint's URL with a password kept it in every run.
    #[test]
    fn a_header_keeps_no_password_of_its_url() {
        let h = RunHeader::new("adhoc", "https://me:hunter2@s3.example.com/", "r", None);
        assert_eq!(h.url, "https://me@s3.example.com/");
    }

    /// A recording is written not whole as it begins and finished whole;
    /// one whose sonde was stopped stays not whole, and is finished so by
    /// the next reader once no sonde holds it (39.0).
    #[test]
    fn a_run_is_whole_only_once_finished_and_one_stopped_is_settled_so() {
        let dir = tempfile::tempdir().unwrap();
        let mut h = RunHeader::new("e", "u", "r", Some("python3 etl.py".into()));
        h.incomplete = true;
        // ended whole
        let whole = dir.path().join("whole.sonde");
        let w = RunWriter::create(&whole, &h).unwrap();
        let held = w.hold();
        drop(w);
        finish(&whole, Some((Utc::now(), 10.0))).unwrap();
        drop(held);
        assert!(!read_header(&whole).unwrap().incomplete);
        // stopped: while its sonde lives it is left alone, then settled
        let stopped = dir.path().join("stopped.sonde");
        let w = RunWriter::create(&stopped, &h).unwrap();
        w.flush().unwrap();
        if cfg!(unix) {
            assert!(live(&stopped));
            assert!(
                !settle(&stopped),
                "a live recording is no reader's to finish"
            );
        }
        drop(w);
        if cfg!(unix) {
            assert!(!live(&stopped));
            assert!(settle(&stopped));
            assert!(is_compressed(&stopped));
            assert!(read_header(&stopped).unwrap().incomplete);
            assert!(!settle(&stopped), "once");
        }
        // requests lost: finished, and not whole
        let lost = dir.path().join("lost.sonde");
        drop(RunWriter::create(&lost, &h).unwrap());
        finish_as(
            &lost,
            Some(Ended {
                start: Utc::now(),
                ms: 10.0,
                exit: None,
            }),
            true,
        )
        .unwrap();
        // finished just now, and so compressed: on every system no
        // recording, though written this minute (Windows keeps no locks)
        assert!(is_compressed(&lost));
        assert!(!live(&lost));
        let lh = read_header(&lost).unwrap();
        assert!(lh.incomplete && lh.program_ms.is_some());
    }

    /// A reader at the moment a recording begins never takes it for one
    /// stopped: its lock is held before its header says it is incomplete.
    #[cfg(unix)]
    #[test]
    fn a_recording_as_it_begins_is_never_settled() {
        let dir = tempfile::tempdir().unwrap();
        let mut h = RunHeader::new("e", "u", "r", Some("python3 etl.py".into()));
        h.incomplete = true;
        for i in 0..100 {
            let path = dir.path().join(format!("r{i}.sonde"));
            let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let reader = std::thread::spawn({
                let (path, done) = (path.clone(), done.clone());
                move || {
                    let mut settled = false;
                    while !done.load(std::sync::atomic::Ordering::SeqCst) {
                        settled |= settle(&path);
                    }
                    settled
                }
            });
            let w = RunWriter::create(&path, &h).unwrap();
            w.flush().unwrap();
            done.store(true, std::sync::atomic::Ordering::SeqCst);
            assert!(!reader.join().unwrap(), "a live recording was settled");
            assert!(!is_compressed(&path));
            drop(w);
        }
    }

    /// `run -o FILE` killed leaves `.FILE.<pid>.<n>.recording`: found, put
    /// at FILE (or beside it, when FILE is there), not whole; an empty one
    /// (a full disk) removed; a live one left (39.0).
    #[cfg(unix)]
    #[test]
    fn a_recording_left_by_a_killed_run_is_put_in_its_place() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("r.sonde");
        let mut h = RunHeader::new("e", "u", "r", Some("python3 etl.py".into()));
        h.incomplete = true;
        let left = dir.path().join(".r.sonde.123.456.recording");
        drop(RunWriter::create(&left, &h).unwrap());
        std::fs::write(dir.path().join(".r.sonde.124.457.recording"), "").unwrap();
        let going = recording_path(&target);
        let w = RunWriter::create(&going, &h).unwrap();
        // (another file's recording is not this one's)
        let other = dir.path().join(".rr.sonde.1.2.recording");
        drop(RunWriter::create(&other, &h).unwrap());
        assert_eq!(recover(&target, true), vec![target.clone()]);
        assert!(read_header(&target).unwrap().incomplete);
        assert!(is_compressed(&target));
        assert!(!left.exists());
        assert!(!dir.path().join(".r.sonde.124.457.recording").exists());
        assert!(going.exists() && other.exists());
        drop(w);
        // FILE there: beside it
        let again = recover(&target, true);
        assert_eq!(again.len(), 1);
        assert_ne!(again[0], target);
        assert!(!going.exists());
    }

    /// Many runs begun in one second: each its own file, none written
    /// over (the name is taken with `create_new`, not checked then opened).
    #[test]
    fn runs_begun_at_once_each_get_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let paths: Vec<std::path::PathBuf> = std::thread::scope(|s| {
            let made: Vec<_> = (0..24)
                .map(|i| {
                    let dir = dir.path();
                    s.spawn(move || {
                        let path = fresh_path(dir, "20261113-120000-etl");
                        let mut h = RunHeader::new("e", "u", "r", None);
                        h.name = Some(format!("run {i}"));
                        RunWriter::create(&path, &h).unwrap().flush().unwrap();
                        path
                    })
                })
                .collect();
            made.into_iter().map(|h| h.join().unwrap()).collect()
        });
        let names: std::collections::BTreeSet<_> = paths.iter().collect();
        assert_eq!(names.len(), 24);
        let mut runs: Vec<String> = paths
            .iter()
            .map(|p| RunFile::open(p).unwrap().header.name.unwrap())
            .collect();
        runs.sort();
        runs.dedup();
        assert_eq!(runs.len(), 24, "each file holds its own run");
        // one that comes to nothing leaves nothing
        let p = fresh_path(dir.path(), "x");
        assert!(p.is_file());
        unreserve(&p);
        assert!(!p.exists());
    }

    /// A write that fails is said at the end, with the first error.
    #[test]
    fn requests_not_written_are_counted_with_the_first_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.sonde");
        let w = RunWriter::create(&path, &RunHeader::new("e", "u", "r", None)).unwrap();
        assert_eq!(w.not_written(), None);
        // a file that refuses writes, as a full disk does
        w.out.lock().file = BufWriter::new(Box::new(File::open(&path).unwrap()));
        for id in 1..=3 {
            w.write(&Record {
                id,
                ..Default::default()
            });
        }
        let said = w.not_written().unwrap();
        assert!(said.starts_with("3 requests not written: "), "{said}");
    }

    /// Requests written from many threads at once: each in the file once,
    /// whole, in some order, with the program's output between them.
    #[test]
    fn many_writers_at_once_leave_every_record_whole() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.sonde");
        let w = RunWriter::create(&path, &RunHeader::new("e", "u", "r", None)).unwrap();
        let (threads, each) = (16u64, 2_000u64);
        std::thread::scope(|s| {
            for t in 0..threads {
                let w = &w;
                s.spawn(move || {
                    for i in 0..each {
                        let mut r = Record {
                            id: t * each + i + 1,
                            kind: "GetObject".into(),
                            ..Default::default()
                        };
                        // some larger than a batch's buffer of lines
                        if i % 500 == 0 {
                            r.rare_mut().request_body = Some("x".repeat(100_000));
                        }
                        w.write(&r);
                        if i % 400 == 0 {
                            w.write_log(&format!("thread {t} at {i}\n"));
                        }
                    }
                });
            }
        });
        w.flush().unwrap();
        // read while the writer is still open, as the app reads a live run
        let run = RunFile::open(&path).unwrap();
        let mut ids: Vec<u64> = run.records.iter().map(|r| r.id).collect();
        ids.sort_unstable();
        assert_eq!(ids, (1..=threads * each).collect::<Vec<_>>());
        assert_eq!(run.logs.len() as u64, threads * each.div_ceil(400));
        assert_eq!(w.not_written(), None);
    }

    /// What is sent is written within a moment, flushed or not; dropped,
    /// the writer writes all it was sent; a finished run holds all of it.
    #[test]
    fn what_is_sent_is_written_soon_and_all_of_it_at_the_end() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.sonde");
        let w = RunWriter::create(&path, &RunHeader::new("e", "u", "r", None)).unwrap();
        let rec = |id| Record {
            id,
            kind: "GetObject".into(),
            ..Default::default()
        };
        w.write(&rec(1));
        // a live reader sees it without a flush, within the batch's time
        let seen = std::time::Instant::now();
        while RunFile::open(&path).unwrap().records.is_empty() {
            assert!(seen.elapsed() < Duration::from_secs(10), "never written");
            std::thread::sleep(Duration::from_millis(5));
        }
        for id in 2..=5_000 {
            w.write(&rec(id));
        }
        drop(w);
        finish(&path, None).unwrap();
        let run = RunFile::open(&path).unwrap();
        let ids: std::collections::BTreeSet<u64> = run.records.iter().map(|r| r.id).collect();
        assert_eq!(ids, (1..=5_000).collect());
    }

    /// A disk full for a moment, in the middle of a line: that line is the
    /// file's last, torn, and the records before it are read.
    #[test]
    fn a_write_that_fails_mid_line_leaves_only_the_last_line_torn() {
        /// Takes `room` bytes, refuses once, then takes everything.
        struct Full {
            to: std::sync::Arc<Mutex<Vec<u8>>>,
            room: usize,
        }
        impl Write for Full {
            fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
                if self.room == 0 {
                    self.room = usize::MAX;
                    return Err(std::io::Error::other("no space left on device"));
                }
                let n = b.len().min(self.room);
                self.room = self.room.saturating_sub(n);
                self.to.lock().extend_from_slice(&b[..n]);
                Ok(n)
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.sonde");
        let w = RunWriter::create(&path, &RunHeader::new("e", "u", "r", None)).unwrap();
        let mut text = std::fs::read(&path).unwrap();
        let to = std::sync::Arc::new(Mutex::new(vec![]));
        w.out.lock().file = BufWriter::new(Box::new(Full {
            to: to.clone(),
            room: 30_000,
        }));
        for id in 1..=4 {
            let mut r = Record {
                id,
                ..Default::default()
            };
            // larger than the writer's buffer: written while it is made
            r.rare_mut().request_body = Some("x".repeat(20_000));
            w.write(&r);
        }
        w.flush().ok();
        drop(w);
        text.extend_from_slice(&to.lock());
        std::fs::write(&path, &text).unwrap();
        let run = RunFile::open(&path).unwrap();
        assert_eq!(run.records.len(), 1, "the first, whole; the second torn");
    }

    /// A run, its counts and its verdicts are their user's alone.
    #[cfg(unix)]
    #[test]
    fn what_a_recording_leaves_is_0600() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("runs").join("s.sonde");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let w = RunWriter::create(&path, &RunHeader::new("e", "u", "r", None)).unwrap();
        w.write(&Record {
            id: 1,
            kind: "GetObject".into(),
            ..Default::default()
        });
        w.flush().unwrap();
        drop(w);
        compress(&path).unwrap();
        crate::trial::save(&path, &[]).unwrap();
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&path), 0o600);
        assert_eq!(mode(&path.with_file_name(crate::index::FILE)), 0o600);
    }

    /// docs/dev/run-format.md's promises: the fewest fields a line needs,
    /// fields not known passed over, a newer format refused by name.
    #[test]
    fn the_format_as_its_spec_says() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.sonde");
        let least = concat!(
            r#"{"format":"sonde-run","version":2,"created":"2026-11-12T10:00:00Z","endpoint":"e","url":"","region":"","later":{"x":1}}"#,
            "\n",
            r#"{"id":1,"time":"2026-11-12T10:00:00.001Z","endpoint":"e","kind":"GetObject","method":"GET","url":"","query":[],"latencyMs":3.5,"retries":0,"requestHeaders":[],"responseHeaders":[],"later":true}"#,
            "\n",
            r#"{"log":{"time":"2026-11-12T10:00:00.002Z","text":"hi\n"},"later":1}"#,
            "\n",
        );
        std::fs::write(&path, least).unwrap();
        let s = RunFile::open(&path).unwrap();
        assert_eq!(s.records.len(), 1);
        assert_eq!(
            (s.records[0].status, s.records[0].bucket.as_ref()),
            (None, None)
        );
        assert_eq!(s.records[0].kind, "GetObject");
        assert_eq!(s.logs.len(), 1);
        assert_eq!(s.header.sonde, None);
        // how it was recorded is not known of a run that does not say
        // (one written before 33.0), and is written only when there is
        // something to say
        let h = &s.header;
        assert_eq!(
            (
                h.path_style,
                h.ca_file.as_deref(),
                h.tls,
                h.policy.as_deref()
            ),
            (false, None, false, None)
        );
        let plain = serde_json::to_string(&RunHeader::new("e", "u", "r", None)).unwrap();
        for field in ["pathStyle", "caFile", "tls", "policy"] {
            assert!(!plain.contains(field), "{plain}");
        }
        let said = least.replacen(
            r#""later":{"x":1}"#,
            r#""pathStyle":true,"caFile":"/etc/ca.pem","tls":true,"policy":"no-delete""#,
            1,
        );
        std::fs::write(&path, &said).unwrap();
        let h = RunFile::open(&path).unwrap().header;
        assert_eq!(
            (
                h.path_style,
                h.ca_file.as_deref(),
                h.tls,
                h.policy.as_deref()
            ),
            (true, Some("/etc/ca.pem"), true, Some("no-delete"))
        );
        let again = serde_json::to_value(&h).unwrap();
        assert_eq!(
            (
                &again["pathStyle"],
                &again["caFile"],
                &again["tls"],
                &again["policy"]
            ),
            (
                &true.into(),
                &"/etc/ca.pem".into(),
                &true.into(),
                &"no-delete".into()
            )
        );
        std::fs::write(&path, least).unwrap();
        // a line short of a required field is not a record
        std::fs::write(&path, least.replace(r#""latencyMs":3.5,"#, "")).unwrap();
        assert!(RunFile::open(&path).is_err());
        // what this sonde writes names it, and calls the S3 call its kind
        let h = RunHeader::new("e", "u", "r", None);
        assert_eq!(h.sonde.as_deref(), Some(env!("CARGO_PKG_VERSION")));
        assert_eq!(h.version, VERSION);
        let line = serde_json::to_value(&s.records[0]).unwrap();
        assert_eq!(
            (line["kind"].as_str(), line.get("operation")),
            (Some("GetObject"), None)
        );
        // newer: refused, by name
        let newer = least.replacen(r#""version":2,"#, r#""version":4,"sonde":"21.0.0","#, 1);
        std::fs::write(&path, &newer).unwrap();
        let e = RunFile::open(&path).unwrap_err();
        assert!(
            e.contains("written by sonde 21.0.0, format 4;")
                && e.contains("reads formats 2 and 3: update sonde"),
            "{e}"
        );
        std::fs::write(&path, least.replacen(r#""version":2"#, r#""version":5"#, 1)).unwrap();
        let e = RunFile::open(&path).unwrap_err();
        assert!(e.contains("written by another sonde, format 5"), "{e}");
        // format 3: where the program was and what it used, in lines a
        // reader of its requests may skip
        let three = format!(
            "{}{}\n{}\n",
            least.replacen(r#""version":2"#, r#""version":3"#, 1),
            r#"{"places":{"pid":7,"time":1000,"known":0,"names":["a.py:1 f"],"at":[[0,10,0,0]]}}"#,
            r#"{"usage":{"time":1000,"at":[[0,0,2048],[20000,10000,4096]]}}"#
        );
        std::fs::write(&path, &three).unwrap();
        let s = RunFile::open(&path).unwrap();
        assert_eq!((s.records.len(), s.vitals.usage.len()), (1, 2));
        assert_eq!(s.vitals.processes.len(), 1);
        // older: refused too, never read in part
        std::fs::write(&path, least.replacen(r#""version":2"#, r#""version":1"#, 1)).unwrap();
        let e = RunFile::open(&path).unwrap_err();
        assert!(
            e.contains("format 1; this sonde") && e.ends_with("reads formats 2 and 3"),
            "{e}"
        );
        std::fs::write(&path, least.replacen("sonde-run", "har", 1)).unwrap();
        assert!(
            RunFile::open(&path)
                .unwrap_err()
                .contains("not a sonde run")
        );
    }

    #[test]
    fn round_trip_and_torn_tail() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.sonde");
        let w = RunWriter::create(
            &path,
            &RunHeader::new("r2", "https://x.r2.dev", "auto", Some("app".into())),
        )
        .unwrap();
        for i in 0..3 {
            w.write(&Record {
                id: i,
                kind: "GetObject".into(),
                ..Default::default()
            });
        }
        w.write_log("hello\r\n");
        w.flush().unwrap();
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap();
        f.write_all(b"{\"id\": 9, \"oper").unwrap();
        let s = RunFile::open(&path).unwrap();
        assert_eq!(s.header.endpoint, "r2");
        assert_eq!(s.records.len(), 3);
        assert_eq!(s.records[2].id, 2);
        assert_eq!(s.logs.len(), 1);
        assert_eq!(s.logs[0].text, "hello\r\n");
    }

    /// A run of `n` requests with headers, written as a recording is.
    fn recorded(path: &Path, n: u64) {
        let w = RunWriter::create(
            path,
            &RunHeader::new("r2", "https://x.r2.dev", "auto", Some("app".into())),
        )
        .unwrap();
        for i in 0..n {
            w.write(&Record {
                id: i + 1,
                kind: "GetObject".into(),
                method: "GET".into(),
                key: Some(format!("k{i}").into()),
                status: Some(200),
                rare: reqlog::Rare {
                    url: format!("https://x.r2.dev/b/k{i}"),
                    host_id: Some("host".into()),
                    ..Default::default()
                }
                .into(),
                lists: reqlog::Lists {
                    request_headers: vec![
                        reqlog::Header::new("Authorization", "AWS4-HMAC-SHA256 Credential=…"),
                        reqlog::Header::new("user-agent", "aws-sdk-java/2.25"),
                        reqlog::Header::new("Range", "bytes=0-9"),
                    ],
                    response_headers: vec![
                        reqlog::Header::new("x-amz-request-id", format!("{i:016X}")),
                        reqlog::Header::new("ETag", "\"abc\""),
                    ],
                    ..Default::default()
                }
                .into(),
                ..Default::default()
            });
            if i % 500 == 0 {
                w.write_log(&format!("at {i}\n"));
            }
        }
        w.flush().unwrap();
    }

    #[test]
    fn a_large_run_read_in_blocks_on_several_threads_is_in_the_files_order() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("big.sonde");
        // past a block and past the size read on one thread
        recorded(&path, 6000);
        assert!(std::fs::metadata(&path).unwrap().len() > 2 * CHUNK as u64);
        for compressed in [false, true] {
            if compressed {
                compress(&path).unwrap();
            }
            let s = RunFile::open(&path).unwrap();
            assert_eq!(s.records.len(), 6000);
            assert!(
                s.records
                    .iter()
                    .enumerate()
                    .all(|(i, r)| r.id == i as u64 + 1)
            );
            assert_eq!(s.records[5999].key.as_deref(), Some("k5999"));
            assert_eq!(s.logs.len(), 12);
            assert_eq!(s.logs[11].text, "at 5500\n");
        }
    }

    /// A lean reading is for what a run amounts to: the program's output,
    /// which no analysis reads, is kept only by the reading that asks for it.
    #[test]
    fn a_lean_reading_keeps_the_programs_output_only_when_asked() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("talkative.sonde");
        recorded(&path, 6000);
        for compressed in [false, true] {
            if compressed {
                compress(&path).unwrap();
            }
            let whole = RunFile::open(&path).unwrap();
            assert_eq!(whole.logs.len(), 12);
            let lean = RunFile::open_lean(&path).unwrap();
            assert!(lean.logs.is_empty(), "{} chunks kept", lean.logs.len());
            assert_eq!(lean.records.len(), 6000);
            let asked = RunFile::open_lean_with_logs(&path).unwrap();
            assert_eq!(asked.logs.len(), 12);
            assert_eq!(asked.logs[11].text, "at 5500\n");
            // lean either way: the records are the same
            assert!(asked.records[0].rare().url.is_empty());
            assert_eq!(
                serde_json::to_string(&asked.records).unwrap(),
                serde_json::to_string(&lean.records).unwrap()
            );
        }
        // a line of output that does not read is still not a run's, kept or not
        let plain = dir.path().join("bad.sonde");
        recorded(&plain, 3);
        let mut text = std::fs::read_to_string(&plain).unwrap();
        let at = text.find("{\"log\":").unwrap();
        text.insert_str(at, "{\"log\":{\"time\":7}}\n");
        std::fs::write(&plain, text).unwrap();
        for keep in [Keep::All, Keep::Analysis, Keep::AnalysisAndLogs] {
            let e = RunFile::read(&plain, keep).unwrap_err();
            assert!(e.starts_with("line "), "{keep:?}: {e}");
        }
    }

    #[test]
    fn a_torn_last_line_is_skipped_and_a_bad_line_elsewhere_is_named() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("torn.sonde");
        recorded(&path, 3000);
        let whole = std::fs::read(&path).unwrap();
        // the recorder killed mid-write: the last line has no end
        std::fs::write(&path, &whole[..whole.len() - 40]).unwrap();
        assert_eq!(RunFile::open(&path).unwrap().records.len(), 2999);
        // a line that is no record in the middle: not a run, and which line
        let mut bad = whole.clone();
        let at = bad
            .iter()
            .enumerate()
            .filter(|(_, b)| **b == b'\n')
            .nth(1500)
            .unwrap()
            .0;
        bad.splice(at + 1..at + 1, b"{\"id\": \"x\"}\n".iter().copied());
        std::fs::write(&path, &bad).unwrap();
        let e = RunFile::open(&path).unwrap_err();
        assert!(e.starts_with("line 1502: "), "{e}");
    }

    #[test]
    fn a_compressed_run_cut_short_is_read_up_to_its_cut_and_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cut.sonde");
        recorded(&path, 6000);
        compress(&path).unwrap();
        let whole = RunFile::read_said(&path, Keep::All).unwrap();
        assert_eq!((whole.run.records.len(), whole.cut), (6000, None));
        // a partial copy: the gzip stream stops in its middle
        let bytes = std::fs::read(&path).unwrap();
        for keep in [bytes.len() / 3, bytes.len() * 2 / 3, bytes.len() - 4] {
            std::fs::write(&path, &bytes[..keep]).unwrap();
            let r = RunFile::read_said(&path, Keep::Analysis).unwrap();
            let n = r.run.records.len();
            assert!(n > 0 && n <= 6000, "{n}");
            assert!(
                r.run
                    .records
                    .iter()
                    .enumerate()
                    .all(|(i, r)| r.id == i as u64 + 1)
            );
            let said = r.cut.expect("said");
            assert!(
                said.contains(&format!("read up to there, {n} requests")),
                "{said}"
            );
            // and every reader of it agrees: opened, counted
            assert_eq!(RunFile::open(&path).unwrap().records.len(), n);
            assert_eq!(crate::summary::counted(&path).unwrap().requests, n as u64);
        }
    }

    #[test]
    fn a_file_that_is_no_run_is_told_from_one_that_could_not_be_read() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x.sonde");
        let bad = |e: Result<Opened, ReadError>| match e {
            Err(ReadError::Bad(why)) => why,
            Err(other) => panic!("{other:?}"),
            Ok(_) => panic!("read"),
        };
        assert!(matches!(
            RunFile::read_said(&path, Keep::All),
            Err(ReadError::Io(_))
        ));
        std::fs::write(&path, b"").unwrap();
        assert_eq!(bad(RunFile::read_said(&path, Keep::All)), "empty run file");
        // compressed, and unreadable from its first byte: damaged, not empty
        recorded(&path, 10);
        compress(&path).unwrap();
        let mut spoilt = std::fs::read(&path).unwrap();
        spoilt[10..].fill(0xff);
        std::fs::write(&path, &spoilt).unwrap();
        let said = bad(RunFile::read_said(&path, Keep::All));
        assert!(said.contains("damaged"), "{said}");
        std::fs::write(&path, b"hello\n").unwrap();
        assert!(bad(RunFile::read_said(&path, Keep::All)).starts_with("not a sonde run"));
        recorded(&path, 10);
        let mut text = std::fs::read(&path).unwrap();
        let at = text.iter().position(|b| *b == b'\n').unwrap() + 1;
        text.splice(at..at, b"garbage\n".iter().copied());
        std::fs::write(&path, &text).unwrap();
        assert!(bad(RunFile::read_said(&path, Keep::All)).starts_with("line 2: "));
    }

    #[test]
    fn a_line_no_record_could_be_is_refused_with_a_message_not_read_into_memory() {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("absurd.sonde");
        // a small file that says it holds one line of 40 MiB
        let mut gz = flate2::write::GzEncoder::new(
            File::create(&path).unwrap(),
            flate2::Compression::fast(),
        );
        let header = RunHeader::new("e", "https://e", "r", None);
        serde_json::to_writer(&mut gz, &header).unwrap();
        gz.write_all(b"\n{\"id\":1,\"url\":\"").unwrap();
        let filler = vec![b'a'; 1 << 20];
        for _ in 0..40 {
            gz.write_all(&filler).unwrap();
        }
        gz.finish().unwrap();
        assert!(std::fs::metadata(&path).unwrap().len() < 1 << 20);
        let e = RunFile::open(&path).unwrap_err();
        assert!(e.contains("a line longer than 32 MiB"), "{e}");
        // the header alone still reads, and so does counting what is there
        assert_eq!(read_header(&path).unwrap().endpoint, "e");
        assert!(crate::summary::counted(&path).is_some_and(|c| c.requests == 0));
    }

    /// A lean read pairs retries by the SDK's numbering as the whole file
    /// does (`show`, `check` and the index against the app): each case of
    /// `an_sdks_numbered_attempts_are_read_as_it_numbered_them`, a key each.
    #[test]
    fn a_lean_read_pairs_an_sdks_attempts_as_the_whole_file_does() {
        let attempt = |id: u64, key: &str, at: i64, status: u16, call: &str, n: u32| Record {
            id,
            time: chrono::DateTime::from_timestamp_millis(1_700_000_000_000 + at).unwrap(),
            kind: "GetObject".into(),
            method: "GET".into(),
            bucket: Some("b".into()),
            key: Some(key.into()),
            status: Some(status),
            latency_ms: 5.0,
            lists: reqlog::Lists {
                request_headers: vec![
                    reqlog::Header::new("amz-sdk-invocation-id", format!("{key}-{call}")),
                    reqlog::Header::new("amz-sdk-request", format!("attempt={n}; max=3")),
                ],
                ..Default::default()
            }
            .into(),
            ..Default::default()
        };
        let records = [
            // two calls, the second right after the first failed: no retry
            attempt(1, "two", 0, 503, "a", 1),
            attempt(2, "two", 100, 200, "b", 1),
            // one call's second attempt, past the window: its retry
            attempt(3, "late", 0, 503, "a", 1),
            attempt(4, "late", 90_000, 200, "a", 2),
            // three attempts at a steady pace: two retries
            attempt(5, "three", 0, 503, "a", 1),
            attempt(6, "three", 1_000, 503, "a", 2),
            attempt(7, "three", 2_000, 200, "a", 3),
            // a call whose last attempt failed: given up, once
            attempt(8, "lost", 0, 503, "a", 1),
            attempt(9, "lost", 1_000, 503, "a", 2),
            // sent again under the same number
            attempt(10, "same", 0, 503, "a", 1),
            attempt(11, "same", 1_000, 200, "a", 1),
        ];
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sdk.sonde");
        let w = RunWriter::create(&path, &RunHeader::new("e", "http://e", "r", None)).unwrap();
        for r in &records {
            w.write(r);
        }
        w.flush().unwrap();
        let full = RunFile::open(&path).unwrap().records;
        let lean = RunFile::open_lean(&path).unwrap().records;
        let given = |rs: &[Record]| -> Vec<u64> {
            rs.iter()
                .zip(crate::signals::gave_up(rs))
                .filter(|(_, g)| *g)
                .map(|(r, _)| r.id)
                .collect()
        };
        assert_eq!(crate::signals::retries(&full), 5);
        assert_eq!(crate::signals::retries(&lean), 5);
        assert_eq!(given(&full), [1, 9]);
        assert_eq!(given(&lean), [1, 9]);
        // a call of one attempt shares its lists: its id is not kept
        let alone = lean.iter().find(|r| r.id == 2).unwrap();
        assert!(
            alone
                .request_headers()
                .iter()
                .all(|h| h.name != "amz-sdk-invocation-id")
        );
        let retried = lean.iter().find(|r| r.id == 4).unwrap();
        assert!(
            retried
                .request_headers()
                .iter()
                .any(|h| h.name == "amz-sdk-invocation-id"
                    && *h.value == call_of(call_hash("late-a")))
        );

        // a growing recording read lean, then on as it is appended to: the
        // same as the whole file read lean, a call's attempts split across
        // the two reads included (records 3 and 4, 5 and 6)
        let path = dir.path().join("live.sonde");
        let w = RunWriter::create(&path, &RunHeader::new("e", "http://e", "r", None)).unwrap();
        let split = [1, 2, 3, 5];
        for r in records.iter().filter(|r| split.contains(&r.id)) {
            w.write(r);
        }
        w.flush().unwrap();
        let from = complete_len(&path).unwrap();
        assert_eq!(from, std::fs::metadata(&path).unwrap().len());
        let (mut live, mut calls) = RunFile::open_lean_live(&path).unwrap();
        for r in records.iter().filter(|r| !split.contains(&r.id)) {
            w.write(r);
        }
        w.flush().unwrap();
        live.read_more_lean(&path, from, &mut calls).unwrap();
        let ids = |rs: &[Record]| -> Vec<(u64, String)> {
            let mut v: Vec<_> = rs
                .iter()
                .map(|r| {
                    let id = r.request_headers().iter().find(|h| h.name == CALL_HEADER);
                    (r.id, id.map(|h| h.value.to_string()).unwrap_or_default())
                })
                .collect();
            v.sort();
            v
        };
        assert_eq!(ids(&live.records), ids(&lean));
        assert_eq!(crate::signals::retries(&live.records), 5);
        assert_eq!(given(&live.records), [1, 9]);
    }

    #[test]
    fn a_lean_reading_keeps_what_findings_read_and_not_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lean.sonde");
        recorded(&path, 3);
        let full = RunFile::open(&path).unwrap();
        let lean = RunFile::open_lean(&path).unwrap();
        let names = |r: &Record| -> Vec<String> {
            r.request_headers()
                .iter()
                .chain(r.response_headers())
                .map(|h| h.name.to_string())
                .collect()
        };
        assert_eq!(names(&full.records[0]).len(), 5);
        assert_eq!(names(&lean.records[0]), ["user-agent", "Range"]);
        assert!(lean.records[0].rare().url.is_empty() && lean.records[0].rare().host_id.is_none());
        assert!(lean.records[0].rare().request_id.is_none());
        // and nothing an operation or a finding is made of
        let mut same = full.records[0].clone();
        super::lean(&mut same);
        assert_eq!(same, lean.records[0]);
        assert_eq!(
            crate::episode::episodes(&full.records),
            crate::episode::episodes(&lean.records)
        );
    }

    /// Every header an analysis asks for by name is one a lean reading
    /// keeps: read from the sources, so a new one cannot be missed.
    #[test]
    fn a_lean_reading_keeps_every_header_an_analysis_asks_for() {
        let sources = [
            include_str!("episode.rs"),
            include_str!("profile.rs"),
            include_str!("signals.rs"),
            include_str!("summary.rs"),
            include_str!("fixes.rs"),
            include_str!("../../proxy/src/fault.rs"),
            include_str!("../../proxy/src/callers.rs"),
            include_str!("view.rs"),
            include_str!("program.rs"),
            include_str!("replay.rs"),
        ];
        let mut asked = Vec::new();
        for src in sources {
            for line in src.lines().filter(|l| !l.trim_start().starts_with("//")) {
                for pat in [
                    "header(r, \"",
                    "response_header(r, \"",
                    "eq_ignore_ascii_case(\"",
                    "has(\"",
                    "const CALLER_HEADER: &str = \"",
                    "const BODY_HASH_HEADER: &str = \"",
                ] {
                    for (i, _) in line.match_indices(pat) {
                        let rest = &line[i + pat.len()..];
                        if let Some(end) = rest.find('"') {
                            asked.push(rest[..end].to_string());
                        }
                    }
                }
            }
        }
        // (names of operations and values are asked for the same way)
        let headers: Vec<&String> = asked
            .iter()
            .filter(|n| n.contains('-') || *n == "range" || *n == "authorization")
            .filter(|n| !n.chars().next().is_some_and(char::is_uppercase))
            .collect();
        assert!(headers.len() >= 8, "{headers:?}");
        // (asked by a replay alone, which reads its run whole)
        let replayed = ["authorization", "aws-chunked", "x-amz-trailer"];
        for h in headers {
            assert!(
                read_by_analysis(h) || replayed.contains(&h.as_str()),
                "an analysis reads {h}, a lean reading drops it"
            );
        }
        for dropped in [
            "etag",
            "content-length",
            "x-amz-checksum-crc32",
            "x-amz-meta-a",
            // (asked of an upload by a replay alone, which reads its run
            // whole; its hash tells a body to who can guess it)
            "x-amz-content-sha256",
        ] {
            assert!(!read_by_analysis(dropped));
        }
    }

    #[test]
    fn a_key_read_a_thousand_times_is_held_once_and_its_operations_share_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hot.sonde");
        let w = RunWriter::create(&path, &RunHeader::new("e", "https://e", "r", None)).unwrap();
        // a key past what text is looked for when it is read (512 bytes)
        let long = "segment/".repeat(100);
        for i in 0..30_000u64 {
            w.write(&Record {
                id: i + 1,
                time: DateTime::from_timestamp_micros(1_700_000_000_000_000 + i as i64 * 20_000)
                    .unwrap(),
                kind: "GetObject".into(),
                method: "GET".into(),
                bucket: Some("b".into()),
                key: Some(format!("{long}{}", i % 3).into()),
                status: Some(200),
                ..Default::default()
            });
        }
        w.flush().unwrap();
        let s = RunFile::open_lean(&path).unwrap();
        let at = |t: &reqlog::Text| t.as_ptr() as usize;
        let keys: std::collections::HashSet<usize> = s
            .records
            .iter()
            .filter_map(|r| r.key.as_ref().map(at))
            .collect();
        assert_eq!(keys.len(), 3);
        let eps = crate::episode::episodes(&s.records);
        assert_eq!(eps.len(), 30_000);
        let targets: std::collections::HashSet<usize> = eps
            .iter()
            .map(|e| at(&e.title_text()[0].args["target"]))
            .collect();
        // (one each in each batch, on each core it was made on)
        assert!(targets.len() < 100, "{}", targets.len());
        assert_eq!(eps[0].title(), format!("GetObject b/{long}0"));
    }

    /// A write's version id says the bucket keeps versions (what a run's
    /// overwrites leave); a read's is dropped, one of its own on each read.
    #[test]
    fn a_lean_reading_keeps_a_writes_version_id_and_not_a_reads() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("versions.sonde");
        let w = RunWriter::create(&path, &RunHeader::new("e", "https://e", "r", None)).unwrap();
        for (id, method, kind) in [(1, "PUT", "PutObject"), (2, "GET", "GetObject")] {
            let mut r = Record {
                id,
                time: DateTime::from_timestamp_micros(1_700_000_000_000_000 + id as i64).unwrap(),
                kind: kind.into(),
                method: method.into(),
                bucket: Some("b".into()),
                key: Some("k".into()),
                status: Some(200),
                ..Default::default()
            };
            r.lists_mut().response_headers = vec![
                reqlog::Header::new("x-amz-version-id", format!("v{id}")),
                reqlog::Header::new("etag", "\"e\""),
            ];
            w.write(&r);
        }
        w.flush().unwrap();
        let s = RunFile::open_lean(&path).unwrap();
        let names = |r: &Record| -> Vec<String> {
            r.response_headers()
                .iter()
                .map(|h| h.name.to_string())
                .collect()
        };
        assert_eq!(names(&s.records[0]), ["x-amz-version-id"]);
        assert!(names(&s.records[1]).is_empty());
        let mut again = RunFile::open(&path).unwrap().records.remove(1);
        super::lean(&mut again);
        assert_eq!(again, s.records[1]);
    }

    #[test]
    fn a_run_of_the_runs_folder_is_counted_as_it_is_compressed() {
        let data = tempfile::tempdir().unwrap();
        let dir = data.path().join("runs");
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("run.sonde");
        recorded(&path, 40);
        compress(&path).unwrap();
        let kept = crate::summary::kept(&path).expect("counted while compressing");
        assert_eq!((kept.requests, kept.errors), (40, 0));
        assert_eq!(kept.shape.iter().sum::<u32>(), 40);
        assert_eq!(kept.program.as_deref(), Some("app"));
        // one written elsewhere (`-o`) gets no index beside it
        let other = data.path().join("out.sonde");
        recorded(&other, 2);
        compress(&other).unwrap();
        assert!(!data.path().join(crate::index::FILE).exists());
    }

    #[test]
    fn a_last_line_longer_than_a_mib_is_gone_back_over_whole() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("long.sonde");
        let head = "{\"format\":\"sonde-run\"}\n";
        let long = "x".repeat(3 << 20);
        // a line being written, longer than a MiB: its start is the end
        std::fs::write(&path, format!("{head}{long}")).unwrap();
        assert_eq!(complete_len(&path).unwrap(), head.len() as u64);
        // once ended, the whole of it
        std::fs::write(&path, format!("{head}{long}\n")).unwrap();
        assert_eq!(
            complete_len(&path).unwrap(),
            (head.len() + long.len() + 1) as u64
        );
        // no line ended at all
        std::fs::write(&path, &long).unwrap();
        assert_eq!(complete_len(&path).unwrap(), 0);
        std::fs::write(&path, "").unwrap();
        assert_eq!(complete_len(&path).unwrap(), 0);
    }

    #[test]
    fn a_request_after_the_recording_ended_is_counted_not_written() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sealed.sonde");
        let w = RunWriter::create(&path, &RunHeader::new("e", "http://e", "r", None)).unwrap();
        let r = |id| Record {
            id,
            time: Utc::now(),
            method: "GET".into(),
            ..Default::default()
        };
        w.write(&r(1));
        w.flush().unwrap();
        w.seal();
        w.write(&r(2));
        w.write_owned(r(3));
        w.write_log("output still written\n");
        assert_eq!(w.late(), 2);
        // late is not lost to a failure: the recording wrote all it had
        assert_eq!(w.not_written(), None);
        drop(w);
        let run = RunFile::open(&path).unwrap();
        assert_eq!(run.records.iter().map(|r| r.id).collect::<Vec<_>>(), [1]);
        assert_eq!(run.logs.len(), 1);
    }
}
