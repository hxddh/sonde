//! `sonde review`: a run as a case for an agent to judge, and the agent's
//! claims held to the run. The case is a text: how to answer, what the run
//! asked of the store (its requests by number), the code that sent them, and
//! what sonde itself found. A claim names requests and facts about them; each
//! fact is one sonde can tell true or false from the recording ([`Fact`]).
//! Nothing here sends anything anywhere, and nothing an agent says is taken
//! at its word: a claim is `proven` by a trial that broke the same data or a
//! write seen lost, `evidence` when every fact it rests on holds, and
//! `unproven` otherwise.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;
use std::path::Path;

use reqlog::Record;
use serde::{Deserialize, Serialize};

use crate::episode::{header, query, response_header};
use crate::phrase::{Phrase, p, plural};
use crate::profile::{end_us, stable, start_us};
use crate::publish::writes_object;
use crate::run::RunFile;
use crate::trial::{Said, Standing as Verdict, Trial};

/// The requests a case shows: past them, those of a kind already shown are
/// counted.
const SHOWN: usize = 600;
/// Of one line of code asking one kind of thing: the first and the last.
const FIRST: usize = 4;
const LAST: usize = 2;
/// The names of a listing's answer, or a batch's.
const NAMES: usize = 24;
/// The code: of one file, and of all of them.
const FILE: usize = 60_000;
const CODE: usize = 200_000;
/// About a line named, in a file longer than that.
const AROUND: usize = 60;
/// The lines of the program's output, the last.
const OUTPUT: usize = 60;
/// The claims read of an answer.
const CLAIMS: usize = 40;

/// What a claim turned out to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Standing {
    /// A trial broke the data it speaks of, or a write is seen lost.
    Proven,
    /// Everything it rests on holds in the recording.
    Evidence,
    /// It names nothing that can be held to the recording, or the recording
    /// says otherwise.
    Unproven,
}

impl Standing {
    pub fn label(self) -> &'static str {
        match self {
            Standing::Proven => "proven",
            Standing::Evidence => "evidence",
            Standing::Unproven => "unproven",
        }
    }
}

/// A fact as an agent writes it: `is`, and the requests it is about.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Fact {
    pub is: String,
    pub read: Option<u64>,
    pub write: Option<u64>,
    /// The write that is gone, or the one between.
    pub lost: Option<u64>,
    pub delete: Option<u64>,
    pub list: Option<u64>,
    pub request: Option<u64>,
    pub first: Option<u64>,
    pub then: Option<u64>,
    /// `code`: a line of the program's, and what it says.
    pub place: Option<String>,
    pub text: Option<String>,
    /// `many`: how many requests the line sent, at the least.
    pub count: Option<usize>,
}

/// A claim as an agent writes it.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Claim {
    pub title: String,
    pub why: String,
    pub change: String,
    pub requests: Vec<u64>,
    pub facts: Vec<Fact>,
    /// The trial that would show it.
    pub trial: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Checked {
    /// The fact's name, as the agent wrote it.
    pub is: String,
    pub holds: bool,
    /// The recording does not hold what would tell: neither so nor not so.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub untold: bool,
    /// What the recording says.
    pub text: Said,
}

/// A claim, held to the run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Judged {
    pub standing: Standing,
    /// The agent's words: what is wrong, why, and what to change.
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub why: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub change: String,
    /// The requests it is about that are in the run, in order.
    pub requests: Vec<u64>,
    /// The lines that sent them.
    pub places: Vec<String>,
    pub facts: Vec<Checked>,
    /// Its requests as a picture.
    #[serde(default, rename = "picture", skip_serializing_if = "Option::is_none")]
    pub evidence: Option<crate::evidence::Evidence>,
    /// Why it stands as it does, where the facts do not say.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub because: Vec<Said>,
    /// The trial that would settle it, not run yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trial: Option<String>,
}

/// An agent's answer, held to the run: the claims by how they stand.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Review {
    /// Who answered, as the user named it (a command's first word).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    pub at: chrono::DateTime<chrono::Utc>,
    pub claims: Vec<Judged>,
    pub proven: usize,
    pub evidence: usize,
    pub unproven: usize,
}

// ------------------------------------------------------------- the case

/// How the agent is to answer. In English: it is said to a program.
const HOW: &str = r#"You are reviewing a program that works with an S3 object store. Below is what one run of it asked of the
store, recorded by sonde; the program's code, where it could be read; and what sonde's own rules found.

First say to yourself what the program is for and what its comments and docstrings promise: that is what it is held to.
Then go through these questions, each against the code and the requests:
 1. Is anything lost: written over, or deleted, by this program or another copy of it, before what needs it has read it?
 2. Is anything missed: a file that comes late, a name not decoded, a page of a listing not asked for, an error passed over?
 3. Is anything stale or mixed: made of an older version, of another run's files, or of its own output?
 4. Is anything stored wrong: under a name in use, in the wrong order, without the type, tags or caching its readers need?
 5. Is anything done twice, or said done when it is not: after a crash, by two copies at once, by a claim that excludes nobody?
 6. Is there plain waste that grows with the data: an object a line, a request for each key where one would do for many, a
    HEAD and then a GET of the same object, a listing for each key, a whole file read for a small part of it?
 7. Is there a wait for nothing? S3 is strongly consistent: what a write stored is read and listed as soon as it is answered.

Claim a mistake in what the data comes to, or waste of several times what the task needs. Not style, and not what costs a
little. A mistake may not have done harm in this run (it needs a second copy of the program, a crash, a refused request, a
file that comes late): say so in "why", and only claim it where the program is plainly meant for that. Many programs are
right. If this one is, answer with no claims: a false claim costs its author more than a missed one. Never claim what the
program guards against (a condition such as If-Match, a check of what a listing left out, an error it prints and exits by),
nor what its comments say it does on purpose and why, when the reason holds.

sonde then holds each claim to the recording. A claim counts only with facts that sonde can check. Use the numbers after #.
The facts there are:
  {"is":"lost-write","read":N,"lost":N,"write":N}   another wrote the object (`lost`) after `read` and before `write`, which put its own over it without having read it again (or its set of tags)
  {"is":"gone-unread","lost":N,"write":N}           what `lost` stored was replaced by `write` and nothing read it between
  {"is":"gone-unread","lost":N,"delete":N}          ... or deleted
  {"is":"never-read","write":N}                     nothing in the run read what `write` stored, after it
  {"is":"stale","read":N,"lost":N,"then":N}         what `read` got was no longer what the object held (`lost` had replaced it) when `then` was sent
  {"is":"unlisted","list":N,"write":N}              the listing did not name the object `write` stored, though it is under its prefix
  {"is":"listed","list":N,"write":N}                the listing named it
  {"is":"after","first":N,"then":N}                 `then` was sent after `first` was answered
  {"is":"overlap","first":N,"then":N}               they were in flight at the same time
  {"is":"same-object","first":N,"then":N}           both are about one object
  {"is":"same-content","first":N,"then":N}          both had the same content (ETag)
  {"is":"other-content","first":N,"then":N}         they had not
  {"is":"failed","request":N}                       it got an error, or no answer
  {"is":"given-up","request":N}                     ... and was not asked again with success
  {"is":"unconditional","write":N}                  a write with no If-Match or If-None-Match
  {"is":"many","place":"file.py:12","count":N}      this line sent, itself or through what it called, at least N requests
  {"is":"code","place":"file.py:12","text":"..."}   the line says this (a part of it, word for word)

"trial" names the trial that would show it, if one would: "crash" (killed just after a write and run again), "two-copies"
(two copies of it at once), "denied" (one request refused for good).

Answer with JSON alone, no other text:
{"claims":[{"title":"one sentence: what goes wrong with the data","why":"how it happens, and when","change":"what to change in the code","requests":[12,15],"facts":[{"is":"code","place":"load.py:40","text":"if n > last"}],"trial":"crash"}]}
Right: {"claims":[]}
"#;

/// The run as a case to judge. `dir`: where its code is read, a run
/// recorded here alone (one from elsewhere names its folder itself, and one
/// whose names are made tokens is not to have its code beside them). What a key or a password
/// reads like is masked in the code and the output.
pub fn case(
    run: &RunFile,
    a: &crate::view::Analysis,
    trials: &[Trial],
    dir: Option<&Path>,
) -> String {
    let mut out = String::from(HOW);
    let say = |out: &mut String, head: &str| {
        let _ = write!(out, "\n## {head}\n\n");
    };
    say(&mut out, "The run");
    if let Some(c) = &run.header.command {
        let _ = writeln!(out, "$ {}", hidden(&reqlog::redact::redact_text(c)));
    }
    let _ = writeln!(
        out,
        "{} requests; it ended with exit code {}.",
        run.records.len(),
        (run.header.program_exit).map_or("unknown".to_string(), |c| c.to_string())
    );
    requests(&mut out, &run.records, &say);
    code(&mut out, run, dir, &say);
    output(&mut out, run, &say);
    own(&mut out, a, trials, &say);
    out
}

/// Heads a part of the case.
type Say<'a> = &'a dyn Fn(&mut String, &str);

/// The frames that led to a request, as the case says them.
fn led(r: &Record) -> String {
    let path = sonde_proxy::callers::path(r);
    path.iter()
        .take(4)
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(" < ")
}

fn requests(out: &mut String, records: &[Record], say: Say) {
    say(out, "Its requests, in the order they were sent");
    out.push_str(
        "#number +when(ms from the first) how long(ms) operation bucket/key status (bytes) … <- the line that sent it < the line that called that\n\n",
    );
    let shown = shown(records);
    let gone: HashMap<usize, Vec<reqlog::Deleted>> =
        crate::detect::batch_deletes(records).into_iter().collect();
    let start = records.iter().map(start_us).min().unwrap_or(0);
    let mut skipped = 0;
    for (i, r) in records.iter().enumerate() {
        if !shown.contains(&i) {
            skipped += 1;
            continue;
        }
        if skipped > 0 {
            let _ = writeln!(out, "… {skipped} more, of the kinds shown");
            skipped = 0;
        }
        line(out, r, start, gone.get(&i).map_or(&[], Vec::as_slice));
    }
    if skipped > 0 {
        let _ = writeln!(out, "… {skipped} more, of the kinds shown");
    }
}

/// The requests a case shows, by their places: all of a short run; of a long
/// one the failures, all that was done to a few of the objects written more
/// than once or deleted, and of each line's each kind the first and the last.
fn shown(records: &[Record]) -> BTreeSet<usize> {
    if records.len() <= SHOWN {
        return (0..records.len()).collect();
    }
    let mut out: BTreeSet<usize> = BTreeSet::new();
    let mut alike: BTreeMap<(String, &str, String, Option<u16>), Vec<usize>> = BTreeMap::new();
    let mut touched: HashMap<u64, (usize, usize)> = HashMap::new();
    for (i, r) in records.iter().enumerate() {
        let place = sonde_proxy::callers::caller(r).unwrap_or_default();
        let on = r.key.as_deref().map(stable).unwrap_or_default();
        (alike.entry((place, r.kind.as_str(), on, r.status)))
            .or_default()
            .push(i);
        if r.key.is_some() && (writes_object(r) || r.kind == "DeleteObject") {
            let t = touched.entry(crate::profile::object_of(r)).or_default();
            t.0 += 1;
        } else if r.key.is_some() {
            (touched.entry(crate::profile::object_of(r)).or_default()).1 += 1;
        }
    }
    let mut groups: Vec<&Vec<usize>> = alike.values().collect();
    groups.sort_by_key(|g| g[0]);
    for g in &groups {
        out.extend(g.iter().take(FIRST));
        out.extend(g.iter().rev().take(LAST));
        if out.len() >= SHOWN {
            return out.into_iter().take(SHOWN).collect();
        }
    }
    let room = |out: &BTreeSet<usize>| out.len() < SHOWN;
    for (i, _) in (records.iter().enumerate()).filter(|(_, r)| r.is_error()) {
        if room(&out) {
            out.insert(i);
        }
    }
    let mut busy: Vec<(u64, usize)> = (touched.iter())
        .filter(|(_, (w, _))| *w > 1)
        .map(|(k, (w, r))| (*k, w + r))
        .collect();
    busy.sort_unstable();
    busy.sort_by_key(|(_, n)| *n);
    let few: BTreeSet<u64> = busy.iter().take(40).map(|(k, _)| *k).collect();
    for (i, r) in records.iter().enumerate() {
        if room(&out) && r.key.is_some() && few.contains(&crate::profile::object_of(r)) {
            out.insert(i);
        }
    }
    out
}

/// An ETag as it is told from another: its start.
fn short(etag: &str) -> &str {
    let e = etag.trim().trim_start_matches("W/").trim_matches('"');
    e.get(..8).unwrap_or(e)
}

fn line(out: &mut String, r: &Record, start: i64, batch: &[reqlog::Deleted]) {
    let ms = |us: i64| us as f64 / 1000.0;
    let _ = write!(
        out,
        "#{} +{:.0} {:.1}ms {} {}/{} {}",
        r.id,
        ms(start_us(r) - start),
        ms(end_us(r) - start_us(r)),
        r.kind.as_str(),
        r.bucket.as_deref().unwrap_or(""),
        r.key.as_deref().unwrap_or(""),
        r.status.map_or("no answer".to_string(), |s| s.to_string()),
    );
    if let Some(c) = crate::episode::code_of(r).filter(|_| r.is_error()) {
        let _ = write!(out, " {c}");
    }
    let bytes = if crate::episode::is_write(r) {
        r.request_bytes.get()
    } else {
        r.response_bytes.get()
    };
    if let Some(b) = bytes.filter(|b| *b > 0) {
        let _ = write!(out, " ({b} B)");
    }
    for name in [
        "prefix",
        "delimiter",
        "start-after",
        "marker",
        "versionId",
        "partNumber",
    ] {
        if let Some(v) = query(r, name).filter(|v| !v.is_empty()) {
            let _ = write!(out, " {name}={v}");
        }
    }
    for name in [
        "range",
        "if-match",
        "if-none-match",
        "if-modified-since",
        "if-unmodified-since",
        "x-amz-copy-source",
        "x-amz-copy-source-if-match",
        "x-amz-metadata-directive",
        "x-amz-tagging",
    ] {
        if let Some(v) = header(r, name) {
            let _ = write!(out, " {}={}", name.trim_start_matches("x-amz-"), hidden(v));
        }
    }
    if let Some(v) = header(r, "amz-sdk-request")
        .and_then(|v| v.strip_prefix("attempt="))
        .and_then(|v| v.split(';').next())
        .filter(|v| *v != "1")
    {
        let _ = write!(out, " attempt={v}");
    }
    if let Some(e) = response_header(r, "etag") {
        let _ = write!(out, " etag={}", short(e));
    }
    if let Some(n) = response_header(r, reqlog::KEYS_HEADER) {
        let _ = write!(out, " names={n}");
        if response_header(r, reqlog::MORE_HEADER).is_some() {
            out.push_str(" (and more, not in this page)");
        }
    }
    if let Some(v) = response_header(r, reqlog::LISTED_HEADER) {
        let mut names = reqlog::named(v);
        let first: Vec<String> = (names.by_ref().take(NAMES))
            .map(|(k, _, size)| format!("{k} ({size} B)"))
            .collect();
        let more = names.count();
        // (a name an earlier listing gave is not kept again)
        let before = response_header(r, reqlog::KEYS_HEADER)
            .and_then(|n| n.parse::<usize>().ok())
            .map_or(0, |n| n.saturating_sub(first.len() + more));
        let mut all = first;
        if more > 0 {
            all.push(format!("… {more} more"));
        }
        if before > 0 {
            all.push(format!(
                "and {before} an earlier listing had named, unchanged"
            ));
        }
        let _ = write!(out, " [{}]", all.join(", "));
    }
    if !batch.is_empty() {
        let first: Vec<&str> = batch.iter().take(NAMES).map(|d| d.0.as_str()).collect();
        let _ = write!(out, " deletes {} [{}", batch.len(), first.join(", "));
        out.push_str(if batch.len() > NAMES { ", …]" } else { "]" });
        if let Some(n) = response_header(r, reqlog::DELETE_ERRORS_HEADER) {
            let _ = write!(out, " of which {n} refused");
        }
    }
    let by = led(r);
    if !by.is_empty() {
        let _ = write!(out, " <- {by}");
    }
    out.push('\n');
}

/// The files that sent requests, by how many they sent.
fn files(records: &[Record]) -> Vec<(String, BTreeSet<u32>)> {
    let mut of: HashMap<String, (usize, BTreeSet<u32>)> = HashMap::new();
    let mut seen: HashMap<String, usize> = HashMap::new();
    for r in records {
        for f in sonde_proxy::callers::path(r) {
            *seen.entry(f).or_default() += 1;
        }
    }
    for (frame, n) in seen {
        let place = frame.split(' ').next().unwrap_or(&frame);
        if let Some((file, line)) = sonde_proxy::callers::code_place(place) {
            let e = of.entry(file).or_default();
            e.0 += n;
            e.1.insert(line);
        }
    }
    let mut all: Vec<(String, (usize, BTreeSet<u32>))> = of.into_iter().collect();
    all.sort_by(|a, b| b.1.0.cmp(&a.1.0).then_with(|| a.0.cmp(&b.0)));
    all.into_iter().map(|(f, (_, l))| (f, l)).collect()
}

fn code(out: &mut String, run: &RunFile, dir: Option<&Path>, say: Say) {
    let mut left = CODE;
    let mut head = false;
    for (file, lines) in files(&run.records) {
        let Some(text) = crate::code::text(dir, &file) else {
            continue;
        };
        let all: Vec<&str> = text.lines().collect();
        let whole = text.len() <= FILE.min(left);
        let mut part = String::new();
        let mut last = 0;
        for (i, l) in all.iter().enumerate() {
            let n = i as u32 + 1;
            let near = |x: &u32| x.abs_diff(n) as usize <= AROUND;
            if !whole && !lines.iter().any(near) {
                continue;
            }
            if i > last {
                part.push_str("   …\n");
            }
            last = i + 1;
            let _ = writeln!(part, "{n:>4}  {}", hidden(l));
            if part.len() > FILE.min(left) {
                part.push_str("   … (cut)\n");
                break;
            }
        }
        if !head {
            say(out, "The program's code, the files that sent requests");
            head = true;
        }
        let _ = write!(out, "### {file}\n\n{part}\n");
        left = left.saturating_sub(part.len());
        if left < 2_000 {
            break;
        }
    }
}

fn output(out: &mut String, run: &RunFile, say: Say) {
    let text: String = run.logs.iter().map(|l| l.text.as_str()).collect();
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    if lines.is_empty() {
        return;
    }
    say(out, "What it printed, the last of it");
    for l in &lines[lines.len().saturating_sub(OUTPUT)..] {
        let cut: String = l.chars().take(400).collect();
        let _ = writeln!(out, "{}", hidden(&reqlog::redact::redact_text(&cut)));
    }
}

fn own(out: &mut String, a: &crate::view::Analysis, trials: &[Trial], say: Say) {
    let found: Vec<String> = (a.observations.iter())
        .filter(|o| o.seen.is_some())
        .map(|o| {
            let when = match &o.needs {
                Some(n) => format!(" (not seen in this run: it needs {})", n.en()),
                None => String::new(),
            };
            format!("- {}{when}", o.text)
        })
        .collect();
    let resting: Vec<String> = (a.why.premises.iter())
        .flat_map(|p| &p.premises)
        .map(|p| format!("- {}", p.text))
        .collect();
    if found.is_empty() && resting.is_empty() && trials.is_empty() {
        return;
    }
    say(out, "What sonde found by its rules");
    out.push_str(
        "Rules, not proof: they miss much, and what follows may be as the program means it.\n\n",
    );
    if !found.is_empty() {
        let _ = writeln!(out, "Mistakes:\n{}\n", found.join("\n"));
    }
    if !resting.is_empty() {
        let _ = writeln!(
            out,
            "Taken for granted (no mistake where the program runs alone):\n{}\n",
            resting.join("\n")
        );
    }
    if !trials.is_empty() {
        out.push_str("Run again under faults:\n");
        for t in trials {
            let _ = writeln!(
                out,
                "- {}: {}. {}",
                t.scenario,
                t.standing.label(),
                t.line()
            );
        }
    }
}

/// A line with what reads like a key or a password masked: an AWS key id,
/// and the quoted value given to a name that says it is a secret.
pub fn hidden(line: &str) -> String {
    const MASK: &str = "«hidden»";
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    // key ids: AKIA…/ASIA…, 20 characters
    while let Some(i) = ["AKIA", "ASIA"].iter().filter_map(|k| rest.find(k)).min() {
        let n = (rest[i..].bytes())
            .take_while(u8::is_ascii_alphanumeric)
            .count();
        out.push_str(&rest[..i]);
        out.push_str(if n >= 16 { MASK } else { &rest[i..i + n] });
        rest = &rest[i + n..];
    }
    out.push_str(rest);
    let low = out.to_ascii_lowercase();
    let named = [
        "secret",
        "password",
        "passwd",
        "token",
        "api_key",
        "apikey",
        "api-key",
        "access_key",
        "private_key",
        "credential",
    ];
    if low.len() != out.len() || !named.iter().any(|w| low.contains(w)) {
        return out;
    }
    // the quoted literal given to such a name, where it could be one
    let mut masked = String::with_capacity(out.len());
    let mut from = 0;
    let mut chars = out.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        masked.push(c);
        if matches!(c, ',' | ';' | '{' | '(') {
            from = i + 1;
        }
        let quote = matches!(c, '"' | '\'' | '`');
        let Some(n) = out[i + 1..].find(c).filter(|_| quote) else {
            continue;
        };
        let end = i + 1 + n;
        let (name, inside) = (&low[from..i], &out[i + 1..end]);
        let secret = name.contains(['=', ':'])
            && named.iter().any(|w| name.contains(w))
            && inside.len() >= 6
            && !inside.contains(' ');
        masked.push_str(if secret { MASK } else { inside });
        masked.push(c);
        while chars.peek().is_some_and(|(j, _)| *j <= end) {
            chars.next();
        }
    }
    masked
}

// ----------------------------------------------------------- the answer

/// The claims of an agent's answer: its JSON, alone or somewhere in what it
/// wrote (a fence, a word before it).
pub fn claims(answer: &str) -> Result<Vec<Claim>, String> {
    #[derive(Deserialize)]
    struct Answer {
        claims: Vec<Claim>,
    }
    let mut why = "no JSON object with `claims` in it".to_string();
    for (i, _) in answer.match_indices('{') {
        let mut one =
            serde_json::Deserializer::from_str(&answer[i..]).into_iter::<serde_json::Value>();
        let Some(Ok(v)) = one.next() else { continue };
        if v.get("claims").is_none() {
            continue;
        }
        match serde_json::from_value::<Answer>(v) {
            Ok(a) => return Ok(a.claims.into_iter().take(CLAIMS).collect()),
            Err(e) => why = e.to_string(),
        }
    }
    Err(why)
}

/// What the recording says of each request, by its number.
struct Told<'a> {
    records: &'a [Record],
    by_id: HashMap<u64, usize>,
    gone: HashMap<usize, Vec<reqlog::Deleted>>,
    dir: Option<&'a Path>,
}

type Held = Result<Phrase, Phrase>;

impl<'a> Told<'a> {
    fn of(&self, id: Option<u64>, what: &str) -> Result<&'a Record, Phrase> {
        let id = id.ok_or_else(|| p("review.no.number", &[("what", what.to_string())]))?;
        (self.by_id.get(&id).map(|i| &self.records[*i]))
            .ok_or_else(|| p("review.no.request", &[("id", id.to_string())]))
    }

    fn object(r: &Record) -> Option<(&str, &str)> {
        Some((r.bucket.as_deref()?, r.key.as_deref()?))
    }

    fn write(&self, id: Option<u64>, what: &str) -> Result<&'a Record, Phrase> {
        let r = self.of(id, what)?;
        if writes_object(r) {
            Ok(r)
        } else {
            Err(p("review.no.write", &[("id", r.id.to_string())]))
        }
    }

    fn same(a: &Record, b: &Record) -> Result<String, Phrase> {
        match (Self::object(a), Self::object(b)) {
            (Some(x), Some(y)) if x == y => Ok(format!("{}/{}", x.0, x.1)),
            _ => Err(p(
                "review.no.same",
                &[("a", a.id.to_string()), ("b", b.id.to_string())],
            )),
        }
    }

    fn after(first: &Record, then: &Record) -> Result<(), Phrase> {
        if start_us(then) >= end_us(first) && first.id != then.id {
            Ok(())
        } else {
            Err(p(
                "review.no.after",
                &[("a", first.id.to_string()), ("b", then.id.to_string())],
            ))
        }
    }

    /// Whether listing `l` named the object. A run keeps a name the first
    /// time a listing gives it, and again once it was written since: one an
    /// earlier listing gave was named here too, unless the run deleted it or
    /// this was but a page. None: not known.
    fn named(&self, l: &Record, of: (&str, &str)) -> Option<bool> {
        let names = |r: &Record| {
            response_header(r, reqlog::LISTED_HEADER)
                .is_some_and(|v| reqlog::named(v).any(|(n, ..)| n == of.1))
        };
        if names(l) {
            return Some(true);
        }
        let told =
            response_header(l, reqlog::LISTED_HEADER).map_or(0, |v| reqlog::named(v).count());
        let gave = response_header(l, reqlog::KEYS_HEADER)?
            .parse::<usize>()
            .ok()?;
        let before = |r: &&Record| r.id != l.id && start_us(r) <= end_us(l);
        if gave <= told
            || !(self.records.iter().filter(before))
                .any(|r| r.bucket.as_deref() == Some(of.0) && names(r))
        {
            return Some(false);
        }
        let page = response_header(l, reqlog::MORE_HEADER).is_some()
            || query(l, "continuation-token").is_some()
            || query(l, "start-after").is_some()
            || query(l, "marker").is_some();
        let gone = (self.records.iter().filter(before)).any(|r| self.deletes(r, of));
        (!page && !gone).then_some(true)
    }

    /// The first read of the object between two times: a GET or a copy of it.
    fn read_between(&self, of: (&str, &str), from: i64, to: i64) -> Option<&'a Record> {
        self.records.iter().find(|r| {
            let is = match r.kind.as_str() {
                "GetObject" | "SelectObjectContent" => Self::object(r) == Some(of),
                "CopyObject" | "UploadPartCopy" => crate::stored::copy_source(r)
                    .is_some_and(|(b, k)| (b.as_str(), k.as_str()) == of),
                _ => false,
            };
            is && !r.is_error() && end_us(r) > from && start_us(r) < to
        })
    }

    /// Whether `r` deleted the object, itself or in a batch.
    fn deletes(&self, r: &Record, of: (&str, &str)) -> bool {
        if !crate::left::made(r) {
            return false;
        }
        match r.kind.as_str() {
            "DeleteObject" => Self::object(r) == Some(of),
            "DeleteObjects" => {
                let refused = r.not_deleted();
                r.bucket.as_deref() == Some(of.0)
                    && !refused.unnamed
                    && !refused.stands(of.1)
                    && (self.by_id.get(&r.id).and_then(|i| self.gone.get(i)))
                        .is_some_and(|d| d.iter().any(|(k, _)| k == of.1))
            }
            _ => false,
        }
    }

    fn fact(&self, f: &Fact) -> Held {
        let id = |r: &Record| r.id.to_string();
        let yes = |key: &'static str, args: &[(&'static str, String)]| Ok(p(key, args));
        let read_again = |by: &Record| Err(p("review.no.unread", &[("id", id(by))]));
        match f.is.as_str() {
            "lost-write" => {
                let (l, w) = (self.of(f.lost, "lost")?, self.of(f.write, "write")?);
                // (a set of tags is written whole, as an object is)
                let tags = [l, w]
                    .iter()
                    .all(|r| r.kind == "PutObjectTagging" && !r.is_error());
                if !tags {
                    self.write(f.lost, "lost")?;
                    self.write(f.write, "write")?;
                }
                let r = self.of(f.read, "read")?;
                let on = Self::same(r, l)?;
                Self::same(l, w)?;
                if start_us(l) < start_us(r) {
                    return Err(p("review.no.after", &[("a", id(r)), ("b", id(l))]));
                }
                Self::after(l, w)?;
                let Some(of) = Self::object(l) else {
                    return Err(p("review.no.write", &[("id", id(l))]));
                };
                let (from, to) = (end_us(l), start_us(w));
                let again = match tags {
                    true => (self.records.iter()).find(|r| {
                        r.kind == "GetObjectTagging"
                            && Self::object(r) == Some(of)
                            && !r.is_error()
                            && end_us(r) > from
                            && start_us(r) < to
                    }),
                    false => self.read_between(of, from, to),
                };
                if let Some(by) = again {
                    return read_again(by);
                }
                yes(
                    "review.is.lost",
                    &[("key", on), ("r", id(r)), ("l", id(l)), ("w", id(w))],
                )
            }
            "gone-unread" => {
                let l = self.write(f.lost, "lost")?;
                let of = Self::object(l).unwrap();
                let end = if f.write.is_some() {
                    let w = self.write(f.write, "write")?;
                    Self::same(l, w)?;
                    w
                } else {
                    let d = self.of(f.delete, "delete")?;
                    if !self.deletes(d, of) {
                        return Err(p("review.no.delete", &[("id", id(d)), ("of", id(l))]));
                    }
                    d
                };
                Self::after(l, end)?;
                if let Some(by) = self.read_between(of, end_us(l), start_us(end)) {
                    return read_again(by);
                }
                let key = format!("{}/{}", of.0, of.1);
                yes(
                    "review.is.gone",
                    &[("key", key), ("l", id(l)), ("w", id(end))],
                )
            }
            "never-read" => {
                let w = self.write(f.write, "write")?;
                match self.read_between(Self::object(w).unwrap(), end_us(w), i64::MAX) {
                    Some(by) => read_again(by),
                    None => yes("review.is.unread", &[("w", id(w))]),
                }
            }
            "stale" => {
                let (r, l, t) = (
                    self.of(f.read, "read")?,
                    self.of(f.lost, "lost")?,
                    self.of(f.then, "then")?,
                );
                let changed = writes_object(l) && Self::same(r, l).is_ok()
                    || Self::object(r).is_some_and(|o| self.deletes(l, o));
                if !changed {
                    return Err(p("review.no.same", &[("a", id(r)), ("b", id(l))]));
                }
                if start_us(l) < start_us(r) {
                    return Err(p("review.no.after", &[("a", id(r)), ("b", id(l))]));
                }
                Self::after(l, t)?;
                yes(
                    "review.is.stale",
                    &[("r", id(r)), ("l", id(l)), ("t", id(t))],
                )
            }
            "unlisted" | "listed" => {
                let l = self.of(f.list, "list")?;
                let w = self.write(f.write, "write")?;
                let (b, k) = Self::object(w).unwrap();
                let under = l.kind.starts_with("ListObject")
                    && l.bucket.as_deref() == Some(b)
                    && k.starts_with(query(l, "prefix").unwrap_or(""));
                if !under {
                    return Err(p("review.no.under", &[("l", id(l)), ("w", id(w))]));
                }
                let empty = response_header(l, reqlog::KEYS_HEADER) == Some("0");
                let names = response_header(l, reqlog::LISTED_HEADER);
                if (names.is_none() && !empty)
                    || response_header(l, reqlog::UNLISTED_HEADER).is_some()
                {
                    return Err(p("review.no.names", &[("l", id(l))]));
                }
                let there = self
                    .named(l, (b, k))
                    .ok_or_else(|| p("review.no.names", &[("l", id(l))]))?;
                let args = [("l", id(l)), ("w", id(w))];
                match (there, f.is == "listed") {
                    (true, true) => yes("review.is.listed", &args),
                    (false, false) => yes("review.is.unlisted", &args),
                    (true, false) => Err(p("review.is.listed", &args)),
                    (false, true) => Err(p("review.is.unlisted", &args)),
                }
            }
            "after" => {
                let (a, b) = (self.of(f.first, "first")?, self.of(f.then, "then")?);
                Self::after(a, b)?;
                yes("review.is.after", &[("a", id(a)), ("b", id(b))])
            }
            "overlap" => {
                let (a, b) = (self.of(f.first, "first")?, self.of(f.then, "then")?);
                let args = [("a", id(a)), ("b", id(b))];
                if a.id != b.id && start_us(a) < end_us(b) && start_us(b) < end_us(a) {
                    yes("review.is.overlap", &args)
                } else {
                    Err(p("review.no.overlap", &args))
                }
            }
            "same-object" => {
                let (a, b) = (self.of(f.first, "first")?, self.of(f.then, "then")?);
                let key = Self::same(a, b)?;
                yes(
                    "review.is.same",
                    &[("key", key), ("a", id(a)), ("b", id(b))],
                )
            }
            "same-content" | "other-content" => {
                let (a, b) = (self.of(f.first, "first")?, self.of(f.then, "then")?);
                let args = [("a", id(a)), ("b", id(b))];
                let of = |r: &Record| {
                    response_header(r, "etag").map(|e| e.trim_matches('"').to_string())
                };
                // (a reading that let the ETags go: two contents of one
                // object it tells apart still, and two of other sizes differ)
                let alike = match (of(a), of(b)) {
                    (Some(x), Some(y)) => x == y,
                    _ if Self::same(a, b).is_ok()
                        && let (Some(x), Some(y)) =
                            (crate::run::content_of(a), crate::run::content_of(b)) =>
                    {
                        x == y
                    }
                    _ if let (Some(x), Some(y)) = (size_of(a), size_of(b))
                        && x != y =>
                    {
                        false
                    }
                    _ => return Err(p("review.no.content", &args)),
                };
                match (alike, f.is == "same-content") {
                    (true, true) => yes("review.is.alike", &args),
                    (false, false) => yes("review.is.unlike", &args),
                    (true, false) => Err(p("review.is.alike", &args)),
                    (false, true) => Err(p("review.is.unlike", &args)),
                }
            }
            "failed" | "given-up" => {
                let r = self.of(f.request, "request")?;
                // (a batch answered 200 with keys it refused failed too)
                let failed = r.is_error()
                    || r.status.is_none()
                    || response_header(r, reqlog::DELETE_ERRORS_HEADER).is_some();
                if !failed {
                    return Err(p("review.no.failure", &[("id", id(r))]));
                }
                let again = (self.records.iter()).find(|x| {
                    x.kind == r.kind
                        && (&x.bucket, &x.key) == (&r.bucket, &r.key)
                        && query(x, "prefix") == query(r, "prefix")
                        && query(x, "partNumber") == query(r, "partNumber")
                        && start_us(x) >= end_us(r)
                        && !x.is_error()
                        && x.status.is_some()
                });
                match again.filter(|_| f.is == "given-up" && r.key.is_some()) {
                    Some(x) => Err(p("review.no.givenup", &[("id", id(r)), ("by", id(x))])),
                    None if f.is == "given-up" => yes("review.is.givenup", &[("id", id(r))]),
                    None => yes("review.is.failed", &[("id", id(r))]),
                }
            }
            "unconditional" => {
                let w = self.write(f.write, "write")?;
                let held = ["if-match", "if-none-match"]
                    .iter()
                    .any(|h| header(w, h).is_some());
                if held {
                    Err(p("review.no.unconditional", &[("w", id(w))]))
                } else {
                    yes("review.is.unconditional", &[("w", id(w))])
                }
            }
            "many" => {
                let at = f.place.as_deref().unwrap_or("").trim();
                let at = at.split(' ').next().unwrap_or("");
                let least = f.count.unwrap_or(2).max(2);
                let sent = (self.records.iter())
                    .filter(|r| {
                        let path = sonde_proxy::callers::path(r);
                        path.iter().any(|f| f.split(' ').next() == Some(at))
                    })
                    .count();
                let args = [("place", at.to_string()), ("n", sent.to_string())];
                if sent >= least {
                    yes("review.is.many", &args)
                } else {
                    Err(p("review.is.many", &args))
                }
            }
            "code" => {
                let place = f.place.as_deref().unwrap_or("").trim();
                let said = f.text.as_deref().unwrap_or("").trim();
                let at = place.split(' ').next().unwrap_or("");
                let args = [("place", at.to_string())];
                let Some((file, n)) = sonde_proxy::callers::code_place(at) else {
                    return Err(p("review.no.line", &args));
                };
                let Some(text) = crate::code::text(self.dir, &file) else {
                    return Err(p("review.no.line", &args));
                };
                // (a line or two off is a miscount, not a lie)
                let bare = |s: &str| s.split_whitespace().collect::<String>();
                let from = (n as usize).saturating_sub(4);
                let near = (text.lines().skip(from).take(7)).map(hidden);
                let near = bare(&near.collect::<Vec<_>>().join("\n"));
                let quoted = bare(said);
                if quoted.len() >= 3 && near.contains(&quoted) {
                    yes("review.is.code", &args)
                } else {
                    Err(p("review.no.code", &args))
                }
            }
            other => Err(p("review.no.fact", &[("is", other.to_string())])),
        }
    }
}

fn said(key: &'static str, args: &[(&'static str, String)]) -> Said {
    Said::new(key, args)
}

fn said_of(p: &Phrase) -> Said {
    let args = p.args.iter().map(|(k, v)| (k.to_string(), v.to_string()));
    Said {
        key: p.key.into(),
        args: args.collect(),
    }
}

/// The claims held to the run they were made of, in the order of how they
/// stand. `trials`: the run's, whatever ran them.
pub fn judge(
    run: &RunFile,
    dir: Option<&Path>,
    trials: &[Trial],
    claims: Vec<Claim>,
    by: Option<String>,
) -> Review {
    let told = Told {
        records: &run.records,
        by_id: (run.records.iter().enumerate())
            .map(|(i, r)| (r.id, i))
            .collect(),
        gone: crate::detect::batch_deletes(&run.records)
            .into_iter()
            .collect(),
        dir,
    };
    let start = run.records.iter().map(start_us).min().unwrap_or(0);
    let batches: Vec<_> = told.gone.iter().map(|(i, k)| (*i, k.clone())).collect();
    let mut all: Vec<Judged> = claims.into_iter().map(|c| one(&told, trials, c)).collect();
    for c in all.iter_mut().filter(|c| c.standing != Standing::Unproven) {
        let own = c.requests.iter().copied().collect();
        c.evidence = crate::evidence::of(&run.records, &batches, &own, start);
    }
    all.sort_by_key(|c| c.standing);
    let n = |s: Standing| all.iter().filter(|c| c.standing == s).count();
    Review {
        by,
        at: sonde_fmt::clock::now(),
        proven: n(Standing::Proven),
        evidence: n(Standing::Evidence),
        unproven: n(Standing::Unproven),
        claims: all,
    }
}

/// The bytes of the object a request stored or read whole, where it says.
fn size_of(r: &Record) -> Option<u64> {
    match r.kind.as_str() {
        "PutObject" => r.request_bytes.get(),
        "GetObject" if r.status == Some(200) => r.response_bytes.get(),
        _ => None,
    }
}

fn one(told: &Told, trials: &[Trial], c: Claim) -> Judged {
    let mut because = Vec::new();
    let mut standing = Standing::Evidence;
    let mut ids: BTreeSet<u64> = BTreeSet::new();
    for id in &c.requests {
        if told.by_id.contains_key(id) {
            ids.insert(*id);
        } else {
            standing = Standing::Unproven;
            because.push(said("review.no.request", &[("id", id.to_string())]));
        }
    }
    let mut facts = Vec::new();
    for f in c.facts.iter().take(12) {
        for id in [
            f.read, f.write, f.lost, f.delete, f.list, f.request, f.first, f.then,
        ]
        .into_iter()
        .flatten()
        .filter(|id| told.by_id.contains_key(id))
        {
            ids.insert(id);
        }
        let said = told.fact(f);
        let untold = (said.as_ref().err())
            .is_some_and(|no| ["review.no.content", "review.no.names"].contains(&no.key));
        facts.push(Checked {
            is: f.is.clone(),
            holds: said.is_ok(),
            untold,
            text: said_of(&said.unwrap_or_else(|no| no)),
        });
    }
    let failed = facts.iter().filter(|f| !f.holds && !f.untold).count();
    // (what the recording cannot tell is no word against a claim, and none
    // for it: then a fact about its requests has to hold)
    let untold = facts.iter().any(|f| f.untold);
    let none = facts.is_empty() || untold && !facts.iter().any(|f| f.holds && f.is != "code");
    if failed > 0 {
        standing = Standing::Unproven;
        because.push(said(
            "review.because.false",
            &[
                ("n", failed.to_string()),
                ("m", facts.len().to_string()),
                ("s", plural(facts.len())),
            ],
        ));
    } else if none {
        standing = Standing::Unproven;
        because.push(said("review.because.none", &[]));
    } else if ids.is_empty() && !facts.iter().any(|f| f.is == "many") {
        standing = Standing::Unproven;
        because.push(said("review.because.requests", &[]));
    }
    let of: Vec<&Record> = (ids.iter())
        .filter_map(|id| told.by_id.get(id))
        .map(|i| &told.records[*i])
        .collect();
    let mut places: Vec<String> = Vec::new();
    for r in &of {
        if let Some(at) = sonde_proxy::callers::edit_place(r).filter(|p| !places.contains(p)) {
            places.push(at);
        }
    }
    // a trial is no word of the agent's: what it says stands over the facts
    let mut trial = None;
    let named = c
        .trial
        .as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty() && *t != "null");
    if let Some(name) = named.filter(|n| sonde_proxy::fault::data_scenario(n).is_some()) {
        match trials.iter().rev().find(|t| t.scenario == name) {
            Some(t) => {
                let args = [("trial", name.to_string())];
                match t.standing {
                    Verdict::Broke | Verdict::Degraded if speaks_of(t, &of, &places) => {
                        if standing == Standing::Evidence {
                            standing = Standing::Proven;
                        }
                        because.push(said("review.because.broke", &args));
                    }
                    // (what is seen in the run itself needs no fault)
                    Verdict::Survived | Verdict::Leftovers if !seen(&facts) => {
                        because.push(said("review.because.survived", &args));
                        standing = Standing::Unproven;
                    }
                    _ => {}
                }
            }
            None => trial = Some(name.to_string()),
        }
    }
    let lost = facts.iter().any(|f| f.holds && f.is == "lost-write");
    if standing == Standing::Evidence && lost {
        standing = Standing::Proven;
        because.push(said("review.because.lost", &[]));
    }
    let cut = |s: String| s.trim().chars().take(1200).collect::<String>();
    Judged {
        standing,
        title: cut(c.title),
        why: cut(c.why),
        change: cut(c.change),
        requests: ids.into_iter().collect(),
        places,
        facts,
        evidence: None,
        because,
        trial,
    }
}

/// Whether a fact that holds is itself of data gone wrong, or could be.
fn seen(facts: &[Checked]) -> bool {
    const HARM: &[&str] = &[
        "lost-write",
        "gone-unread",
        "never-read",
        "stale",
        "unlisted",
        "given-up",
    ];
    facts
        .iter()
        .any(|f| f.holds && HARM.contains(&f.is.as_str()))
}

/// Whether what a trial found wrong is what a claim is about: an object of
/// its shape, or a line of its.
fn speaks_of(t: &Trial, of: &[&Record], places: &[String]) -> bool {
    let Some(d) = &t.data else { return false };
    d.wrong.iter().any(|w| {
        let line = |w: &Option<crate::trial::Where>| {
            let at = (w.as_ref().and_then(|w| w.caller.as_deref()))
                .and_then(|s| s.split(' ').next())
                .map(str::to_string);
            at.is_some_and(|at| {
                places
                    .iter()
                    .any(|p| p.split(' ').next() == Some(at.as_str()))
            })
        };
        let shape = w.key.as_deref().is_some_and(|k| {
            of.iter().any(|r| {
                let whole = format!(
                    "{}/{}",
                    r.bucket.as_deref().unwrap_or(""),
                    r.key.as_deref().unwrap_or("")
                );
                bare(&stable(&whole)) == bare(k)
            })
        });
        shape || line(&w.after) || line(&w.by)
    })
}

/// A key's shape with nothing of what differs from run to run: `{trial}`,
/// `{n}`, `{uuid}` are one.
fn bare(k: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for c in k.chars() {
        match c {
            '{' => {
                inside = true;
                out.push('*');
            }
            '}' => inside = false,
            c if !inside && !c.is_ascii_digit() => out.push(c),
            _ => {}
        }
    }
    out
}

/// A run's review as it was kept, none when it was never reviewed.
pub fn load(run: &Path) -> Option<Review> {
    serde_json::from_value(crate::index::get(run).review?).ok()
}

/// Keeps a run's review with what is known of the run.
pub fn save(run: &Path, review: &Review) {
    if let Ok(v) = serde_json::to_value(review) {
        crate::index::set(run, crate::index::Change::Review(v));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqlog::Header;

    fn asked(id: u64, kind: &str, key: &str, etag: &str) -> Record {
        let mut r = Record {
            id,
            time: chrono::DateTime::from_timestamp_millis(1_700_000_000_000 + 100 * id as i64)
                .unwrap(),
            kind: kind.into(),
            method: if kind == "PutObject" { "PUT" } else { "GET" }.into(),
            bucket: Some("b".into()),
            key: (!key.is_empty()).then(|| key.into()),
            status: Some(200),
            latency_ms: 10.0,
            ..Default::default()
        };
        if !etag.is_empty() {
            r.lists_mut()
                .response_headers
                .push(Header::new("etag", etag));
        }
        r.lists_mut()
            .request_headers
            .push(Header::new("x-sonde-caller", format!("a.py:{id} f")));
        r
    }

    fn run(records: Vec<Record>) -> RunFile {
        let header = r#"{"format":"sonde-run","version":3,"created":"2026-12-28T00:00:00Z","endpoint":"demo","url":"","region":"us-east-1"}"#;
        RunFile {
            header: serde_json::from_str(header).unwrap(),
            records,
            logs: Vec::new(),
            vitals: Default::default(),
            afresh: false,
        }
    }

    fn held(run: &RunFile, answer: &str) -> Judged {
        let claims = claims(answer).unwrap();
        judge(run, None, &[], claims, None).claims.remove(0)
    }

    #[test]
    fn a_lost_write_is_proven_by_the_run_and_not_where_it_was_read_again() {
        let all = vec![
            asked(1, "GetObject", "k", "\"1\""),
            asked(2, "PutObject", "k", "\"2\""),
            asked(3, "PutObject", "k", "\"3\""),
        ];
        let answer = r#"Sure: {"claims":[{"title":"t","facts":[{"is":"lost-write","read":1,"lost":2,"write":3}]}]}"#;
        let c = held(&run(all.clone()), answer);
        assert_eq!(c.standing, Standing::Proven, "{c:?}");
        assert_eq!(c.requests, [1, 2, 3]);
        assert_eq!(c.places, ["a.py:1 f", "a.py:2 f", "a.py:3 f"]);
        let mut again = all;
        again[2].id = 4;
        again[2].time += chrono::Duration::milliseconds(100);
        again.insert(2, asked(3, "GetObject", "k", "\"2\""));
        let c = held(&run(again), &answer.replace("\"write\":3", "\"write\":4"));
        assert_eq!(c.standing, Standing::Unproven);
        assert_eq!(c.facts[0].text.en(), "#3 read it");
    }

    #[test]
    fn a_lost_set_of_tags_is_a_lost_write() {
        let all = vec![
            asked(1, "GetObjectTagging", "k", ""),
            asked(2, "PutObjectTagging", "k", ""),
            asked(3, "PutObjectTagging", "k", ""),
        ];
        let answer = r#"{"claims":[{"title":"t","facts":[{"is":"lost-write","read":1,"lost":2,"write":3}]}]}"#;
        assert_eq!(held(&run(all), answer).standing, Standing::Proven);
    }

    #[test]
    fn a_claim_with_no_fact_or_of_a_request_not_there_is_unproven() {
        let r = run(vec![asked(1, "PutObject", "k", "")]);
        let none = held(&r, r#"{"claims":[{"title":"t","requests":[1]}]}"#);
        assert_eq!(none.standing, Standing::Unproven);
        let gone = held(
            &r,
            r#"{"claims":[{"title":"t","requests":[9],"facts":[{"is":"unconditional","write":1}]}]}"#,
        );
        assert_eq!(gone.standing, Standing::Unproven);
        let odd = held(
            &r,
            r#"{"claims":[{"title":"t","facts":[{"is":"bad-vibes"}]}]}"#,
        );
        assert_eq!(odd.standing, Standing::Unproven);
        let fine = held(
            &r,
            r#"{"claims":[{"title":"t","facts":[{"is":"unconditional","write":1}]}]}"#,
        );
        assert_eq!(fine.standing, Standing::Evidence);
        assert!(claims("I found nothing.").is_err());
        assert!(claims(r#"{"claims":[]}"#).unwrap().is_empty());
    }

    #[test]
    fn a_listing_is_held_to_the_names_it_gave() {
        let mut list = asked(1, "ListObjectsV2", "", "");
        let l = list.lists_mut();
        l.query.push(("prefix".into(), "in/".into()));
        l.response_headers
            .push(Header::new(reqlog::KEYS_HEADER, "1"));
        let named = Header::new(reqlog::LISTED_HEADER, "1700000000 3 in/a\n");
        l.response_headers.push(named);
        let r = run(vec![
            list,
            asked(2, "PutObject", "in/b", ""),
            asked(3, "PutObject", "out/b", ""),
        ]);
        let of = |is: &str, w: u64| {
            let f = format!(
                r#"{{"claims":[{{"title":"t","facts":[{{"is":"{is}","list":1,"write":{w}}}]}}]}}"#
            );
            held(&r, &f).standing
        };
        assert_eq!(of("unlisted", 2), Standing::Evidence);
        assert_eq!(of("listed", 2), Standing::Unproven);
        // (not under what it asked for: it could not have named it)
        assert_eq!(of("unlisted", 3), Standing::Unproven);
        // listed again: a name is kept the first time alone, and `in/a` was
        // among the two this one gave
        let mut again = asked(4, "ListObjectsV2", "", "");
        let l = again.lists_mut();
        l.query.push(("prefix".into(), "in/".into()));
        l.response_headers
            .push(Header::new(reqlog::KEYS_HEADER, "2"));
        let named = Header::new(reqlog::LISTED_HEADER, "1700000002 3 in/b\n");
        l.response_headers.push(named);
        let mut all = r.records.clone();
        all.insert(0, asked(0, "PutObject", "in/a", ""));
        all.push(again);
        let r = run(all);
        let is = |is: &str, w: u64| {
            let f = format!(
                r#"{{"claims":[{{"title":"t","facts":[{{"is":"{is}","list":4,"write":{w}}}]}}]}}"#
            );
            held(&r, &f).standing
        };
        assert_eq!(is("listed", 0), Standing::Evidence);
        assert_eq!(is("listed", 2), Standing::Evidence);
        assert_eq!(is("unlisted", 0), Standing::Unproven);
    }

    #[test]
    fn what_the_recording_cannot_tell_is_no_word_against_a_claim() {
        // (no ETag: whether they are alike is not known)
        let r = run(vec![
            asked(1, "PutObject", "k", ""),
            asked(2, "PutObject", "k", ""),
        ]);
        let unknown = r#"{"is":"other-content","first":1,"then":2}"#;
        let of = |facts: String| {
            held(
                &r,
                &format!(r#"{{"claims":[{{"title":"t","facts":[{facts}]}}]}}"#),
            )
        };
        let alone = of(unknown.into());
        assert_eq!(alone.standing, Standing::Unproven);
        assert!(alone.facts[0].untold && !alone.facts[0].holds);
        let gone = r#"{"is":"gone-unread","lost":1,"write":2}"#;
        let beside = of(format!("{gone},{unknown}"));
        assert_eq!(beside.standing, Standing::Evidence, "{beside:?}");
        let against = r#"{"is":"failed","request":1}"#;
        let refuted = of(format!("{gone},{unknown},{against}"));
        assert_eq!(refuted.standing, Standing::Unproven);
    }

    #[test]
    fn a_secret_in_the_code_is_masked_and_the_rest_is_not() {
        assert_eq!(
            hidden(r#"s3 = client(aws_secret_access_key="abcd1234efgh", region="us-east-1")"#),
            r#"s3 = client(aws_secret_access_key="«hidden»", region="us-east-1")"#
        );
        assert_eq!(hidden("KEY = AKIAIOSFODNN7EXAMPLE"), "KEY = «hidden»");
        assert_eq!(
            hidden(r#"key = "state/latest.json""#),
            r#"key = "state/latest.json""#
        );
        assert_eq!(
            hidden(r#"print("token expired", n)"#),
            r#"print("token expired", n)"#
        );
    }

    #[test]
    fn a_long_run_shows_each_kind_of_request_and_counts_the_rest() {
        let mut all: Vec<Record> = (1..=5000)
            .map(|i| {
                let mut r = asked(i, "GetObject", &format!("in/{i}.csv"), "");
                r.lists_mut().request_headers[0] = Header::new("x-sonde-caller", "a.py:7 f");
                r
            })
            .collect();
        all.push(asked(5001, "PutObject", "out/all.csv", ""));
        let kept = shown(&all);
        assert!(kept.len() < 40, "{}", kept.len());
        assert!(kept.contains(&0) && kept.contains(&5000));
    }
}
