//! The fix loop: a finding followed across a program's runs. A finding is
//! the same finding while its identity is ([`crate::profile::finding_identity`]:
//! its kind and what it is about, never a run's own ids or counts). Between
//! two runs it is *fixed* (gone at any threshold), *less* or *more* (still
//! there at any threshold, its count fallen or grown), *open* (as much) or
//! *new* (none of it before): judged by its count, against its run's
//! requests, by the one rule every count between runs is judged by
//! ([`count_moved`]: an exact test of two Poisson counts), never by a
//! threshold relative to the run's size. One whose count moves with the
//! timing (requests one after another, throttling) is new or fixed by that
//! rule too, not by being there or not. A fixed or less one says the
//! requests its own asks fell by and the time it was predicted to save; the
//! run's wall time is said once, for the run, against the program's own
//! noise ([`noise_ms`]). A run's failed requests are compared by what
//! failed them, as findings of their own.
//! Identities are made by rules of a version ([`crate::profile::IDENTITY_RULES`]), kept
//! with the findings: ones kept under older rules are made again.
//! Each program's findings are kept in its runs folder's index ([`crate::index`]).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use reqlog::Record;
use serde::{Deserialize, Serialize};

use crate::episode::Observation;
use crate::phrase::{Phrase, p, plural};
use crate::profile::{FindingText, RequestPrices, Run, RunChange};
use crate::run::RunHeader;

/// Where a finding stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    /// Gone at any threshold.
    Fixed,
    /// Gone, and so is work of the run before (its command changed, its
    /// workload did, it leaves less): not told from a fix, so none is said
    /// (44.0).
    Gone,
    /// Still there (at any threshold), less of it than in the run before.
    Less,
    /// Not in the run before, at any threshold.
    New,
    /// Still there (at any threshold), more of it than in the run before.
    More,
    /// In this run and the one before, as much of it. (`back`, of 28.0 and
    /// before, reads as open.)
    #[serde(alias = "back")]
    Open,
}

impl State {
    pub fn label(self) -> &'static str {
        match self {
            State::Fixed => "fixed",
            State::Gone => "gone",
            State::Less => "less",
            State::More => "more",
            State::New => "new",
            State::Open => "open",
        }
    }

    /// The word, as a phrase (`fix.fixed`).
    pub fn phrase(self) -> Phrase {
        p(
            match self {
                State::Fixed => "fix.fixed",
                State::Gone => "fix.gone",
                State::Less => "fix.less",
                State::More => "fix.more",
                State::New => "fix.new",
                State::Open => "fix.open",
            },
            &[],
        )
    }
}

/// Requests not sent, time not taken and money not spent, as a finding
/// predicts acting on it saves.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Saving {
    pub requests: usize,
    /// Attributed: its requests' part of the waiting.
    pub ms: f64,
    #[serde(default)]
    pub cost: f64,
    /// The time the run replayed without them is shorter by, the least and
    /// the most ([`crate::depth::Chains`]): modelled, 0 when not known
    /// (kept before 34.9.0).
    #[serde(default, skip_serializing_if = "is_zero_f")]
    pub low: f64,
    #[serde(default, skip_serializing_if = "is_zero_f")]
    pub high: f64,
    /// `low`–`high` were modelled (35.0): a range of 0–0 is then a modelled
    /// saving of none, not one not known.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub modelled: bool,
}

fn is_zero_f(v: &f64) -> bool {
    *v == 0.0
}

impl Saving {
    /// What a finding predicts acting on it saves: its share of its
    /// diagnosis's saving as the plan said it ([`Observation::planned`]),
    /// else its own. 38.0: each finding's own was added up, and two
    /// findings of one key (read once; sent at once) were predicted the
    /// same requests' time twice (155 ms, the plan 108 ms).
    pub fn predicted(o: &Observation) -> Saving {
        let (ms, simulated) = o.planned.unwrap_or((o.saves_ms, o.simulated));
        Saving {
            requests: o.saves_requests,
            ms,
            cost: o.saves_cost,
            low: simulated.map_or(0.0, |r| r.low),
            high: simulated.map_or(0.0, |r| r.high),
            modelled: simulated.is_some(),
        }
    }

    pub fn is_none(&self) -> bool {
        self.requests == 0 && self.ms <= 0.0
    }
}

/// A finding between two runs of a program.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FindingChange {
    pub identity: String,
    pub state: State,
    /// `warn` or `info`.
    pub level: &'static str,
    /// As it reads in the later run (as it read in the earlier, when fixed).
    pub text: String,
    pub phrases: Vec<Phrase>,
    /// As it read in the run before, when it reads otherwise now (less,
    /// more, back).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub was: Option<FindingText>,
    /// How much of it each run had (its count: times listed, requests
    /// throttled or failed), the run before first: what less and more are
    /// judged by.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub counts: Option<[usize; 2]>,
    /// What acting on it was predicted to save (in the run it was found
    /// in, as its plan said it).
    pub predicted: Saving,
    /// The requests of its own asks the later run did not send (fixed and
    /// less), measured between the runs. The run's time is the run's
    /// ([`RunChange::wall_ms`]), never a finding's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saved_requests: Option<usize>,
    /// What it saved, as it is said: `40 fewer requests (1.5 s
    /// attributed)`; none when it neither saved requests nor was predicted to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saved: Option<Phrase>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saved_text: Option<String>,
}

/// What a request asked, as another run of the program asks it again: its
/// kind and what it named, made [`stable`](crate::profile::stable) as a
/// finding's identity is (`HeadObject b/in/part-{n}.json`, a listing with
/// its prefix): a key that holds the run's own id is the same ask in the
/// next run.
pub fn asked(r: &Record) -> String {
    let prefix = r
        .query()
        .iter()
        .find(|(k, _)| k == "prefix")
        .map(|(_, v)| crate::profile::stable(v))
        .unwrap_or_default();
    format!(
        "{} {}/{}?{prefix}",
        r.kind,
        r.bucket.as_deref().unwrap_or(""),
        crate::profile::stable(r.key.as_deref().unwrap_or(""))
    )
}

/// One thing a finding's requests asked ([`asked`]), and what acting on
/// the finding would save of it.
#[derive(Debug, Clone, PartialEq)]
pub struct Ask {
    /// `HeadObject b/in/part-{n}.json?`
    pub asked: String,
    /// Of its requests, those the finding would save.
    pub saved: usize,
    /// Of the run's requests, those that asked it.
    pub all: usize,
    /// The objects the saved requests named that no other request of the
    /// run asked of, whatever its operation: objects the fix does away
    /// with (small reads packed into a shard), not work left undone.
    pub alone: usize,
}

/// What each finding would save, by what its requests asked, by identity.
pub type Asks = BTreeMap<String, Vec<Ask>>;

/// The asks of the findings that name the requests they save. Each ask is
/// made once, its text kept once and its requests by index (a finding of
/// small reads names a request of each of a run's objects). `objects` is
/// each record's object ([`crate::profile::object_of`]), in their order.
pub fn asks_of(records: &[Record], findings: &[Observation], objects: &[u64]) -> Asks {
    let mut saved: Vec<u64> = findings
        .iter()
        .flat_map(|o| o.saved_ids.iter().copied())
        .collect();
    if saved.is_empty() {
        return Asks::new();
    }
    saved.sort_unstable();
    saved.dedup();
    // what each saved request asked: an index into `names`; and its object
    let mut names: HashMap<String, u32> = HashMap::new();
    let mut of_id: Vec<(u64, u32)> = Vec::new();
    let mut named: Vec<(u64, u32)> = Vec::new();
    for (r, &object) in records
        .iter()
        .zip(objects)
        .filter(|(r, _)| saved.binary_search(&r.id).is_ok())
    {
        let next = names.len() as u32;
        let i = *names.entry(asked(r)).or_insert(next);
        of_id.push((r.id, i));
        named.push((object, i));
    }
    // the objects of saved requests another request asks of too
    let mut shared: Vec<u64> = named.iter().map(|&(o, _)| o).collect();
    shared.sort_unstable();
    shared.dedup();
    let mut also = vec![false; shared.len()];
    for (_, object) in records
        .iter()
        .zip(objects)
        .filter(|(r, _)| saved.binary_search(&r.id).is_err())
    {
        if let Ok(at) = shared.binary_search(object) {
            also[at] = true;
        }
    }
    drop(saved);
    let mut alone = vec![0usize; names.len()];
    named.sort_unstable();
    named.dedup();
    for (object, i) in named {
        if shared.binary_search(&object).is_ok_and(|at| !also[at]) {
            alone[i as usize] += 1;
        }
    }
    drop((shared, also));
    // (a request's id twice: its last record's ask, as a map would keep)
    of_id.reverse();
    of_id.sort_by_key(|&(id, _)| id);
    of_id.dedup_by_key(|&mut (id, _)| id);
    // how many of the run's requests asked each
    let mut all = vec![0usize; names.len()];
    {
        let ops: HashSet<&str> = names
            .keys()
            .filter_map(|a| a.split_once(' ').map(|(op, _)| op))
            .collect();
        for r in records.iter().filter(|r| ops.contains(r.kind.as_str())) {
            if let Some(&i) = names.get(asked(r).as_str()) {
                all[i as usize] += 1;
            }
        }
    }
    let mut texts = vec![String::new(); names.len()];
    for (a, i) in names {
        texts[i as usize] = a;
    }
    // each finding's asks, in their order, each with how many it saves
    let mut uses = vec![0u32; texts.len()];
    let mut each: Vec<(&Observation, Vec<(u32, usize)>)> = Vec::new();
    for o in findings.iter().filter(|o| !o.saved_ids.is_empty()) {
        let mut of: Vec<u32> = o
            .saved_ids
            .iter()
            .filter_map(|id| {
                let at = of_id.binary_search_by_key(id, |&(id, _)| id).ok()?;
                Some(of_id[at].1)
            })
            .collect();
        of.sort_unstable();
        let mut counted: Vec<(u32, usize)> = of
            .chunk_by(|a, b| a == b)
            .map(|c| (c[0], c.len()))
            .collect();
        drop(of);
        counted.sort_unstable_by(|a, b| texts[a.0 as usize].cmp(&texts[b.0 as usize]));
        for &(i, _) in &counted {
            uses[i as usize] += 1;
        }
        each.push((o, counted));
    }
    drop(of_id);
    let mut out = Asks::new();
    for (o, counted) in each {
        let asks = counted
            .into_iter()
            .map(|(i, n)| {
                let i = i as usize;
                uses[i] -= 1;
                let asked = if uses[i] == 0 {
                    std::mem::take(&mut texts[i])
                } else {
                    texts[i].clone()
                };
                Ask {
                    asked,
                    saved: n,
                    all: if all[i] == 0 { n } else { all[i] },
                    alone: alone[i].min(n),
                }
            })
            .collect();
        out.insert(o.identity.clone(), asks);
    }
    out
}

/// The objects the fixed of `findings` (of run `a`, against `b`) did away
/// with ([`Ask::alone`]): of each ask, at most as many as `b` asks it less
/// often. Each ask once, though two findings name it. Not one less: a
/// finding still there (60 of 600 small objects read) is the workload's
/// doing as much as a fix's. But small files of a kind that `b` writes none
/// of were packed, though it writes a few of another (47.0).
pub fn freed(findings: &[FindingChange], a: &Run, b: &Run) -> usize {
    let mut by_ask: HashMap<&str, usize> = HashMap::new();
    for (ask, now) in findings
        .iter()
        .filter(|f| matches!(f.state, State::Fixed | State::Less))
        .filter_map(|f| Some((f.state, a.asks.get(&f.identity)?)))
        .flat_map(|(state, asks)| asks.iter().map(move |ask| (state, ask)))
        .filter_map(|(state, ask)| {
            let now = b.counts.get(&ask.asked).copied().unwrap_or(0);
            let packed = now == 0 && ask.asked.starts_with("PutObject ");
            (state == State::Fixed || packed).then_some((ask, now))
        })
    {
        // small files written as fewer are a fix whoever read them: the
        // reads of them go with them (39.0: a JSONL fix read as a smaller
        // workload, its verdict never told). And a job's scratch no longer
        // deleted one by one was written as fewer, or not at all (47.0)
        let one_by_one = ["PutObject ", "DeleteObject "];
        let of = if one_by_one.iter().any(|op| ask.asked.starts_with(op)) {
            ask.saved
        } else {
            ask.alone
        };
        let n = ask.all.saturating_sub(now).min(of);
        let at = by_ask.entry(&ask.asked).or_default();
        *at = (*at).max(n);
    }
    by_ask.values().sum()
}

/// How many of `records` asked each of `wanted`.
pub fn count(records: &[Record], wanted: &HashSet<&str>) -> HashMap<String, usize> {
    let ops: HashSet<&str> = wanted
        .iter()
        .filter_map(|a| a.split_once(' ').map(|(op, _)| op))
        .collect();
    let mut out: HashMap<String, usize> = HashMap::new();
    for r in records.iter().filter(|r| ops.contains(r.kind.as_str())) {
        let a = asked(r);
        if wanted.contains(a.as_str()) {
            *out.entry(a).or_default() += 1;
        }
    }
    out
}

fn text_of(o: &Observation) -> FindingText {
    FindingText {
        text: o.text.clone(),
        phrases: o.phrases.clone(),
    }
}

/// A finding of time alone (requests one after another): what it would
/// save is waiting, not requests.
pub fn of_time(o: &Observation) -> bool {
    o.saves_requests == 0 && o.saves_ms > 0.0
}

/// How much of a finding a run had, when its count moves run to run with
/// the store's or the program's timing (requests one after another, how
/// many were throttled): none for one whose count is the program's alone.
pub fn varying_count(o: &Observation) -> Option<usize> {
    if of_time(o) {
        Some(o.timed_ids.len())
    } else if crate::profile::kind_of(&crate::profile::finding_identity(o)) == "obs.throttled" {
        Some(count_of(o))
    } else {
        None
    }
}

/// What a finding saved, as it is said, once: the requests its own asks
/// fell by, and beside them the time its plan attributed to them, `40
/// fewer requests (1.5 s attributed)`: attribution, said so (D-489); the
/// modelled range is the run's calibration's. The run's time moved for the run, not
/// for one finding: it is said once, for the run. Nothing for one not
/// measured, nor for one that saved no request and predicted no time.
pub fn say_saved(f: &mut FindingChange) {
    let Some(n) = f.saved_requests else {
        return;
    };
    let predicted = (f.predicted.ms >= 0.5).then(|| sonde_fmt::duration(f.predicted.ms));
    let count = || [("n", n.to_string()), ("s", plural(n))];
    let phrase = match (n > 0, predicted) {
        (true, Some(pr)) => {
            let [a, b] = count();
            p("fix.saved", &[a, b, ("p", pr)])
        }
        (true, None) => p("fix.savedRequests", &count()),
        (false, Some(pr)) => p("fix.predicted", &[("p", pr)]),
        (false, None) => return,
    };
    f.saved_text = Some(phrase.en());
    f.saved = Some(phrase);
}

/// What acting on `o` (of run `a`) saved by run `b`: of each request it
/// would save, as many as `b` asks less often, at most those it named.
/// None when `b` was not counted against `a` ([`Run::measure`]).
fn saved_requests(o: &Observation, a: &Run, b: &Run) -> Option<usize> {
    if !b.measured {
        return None;
    }
    Some(a.asks.get(&o.identity).map_or(0, |asks| {
        asks.iter()
            .map(|ask| {
                let now = b.counts.get(&ask.asked).copied().unwrap_or(0);
                ask.all.saturating_sub(now).min(ask.saved)
            })
            .sum()
    }))
}

/// The requests of `a`'s findings that `b` no longer sends, each thing
/// asked once though two findings name it ([`saved_requests`]'s, of every
/// finding).
fn gone_requests(a: &Run, b: &Run) -> usize {
    if !b.measured {
        return 0;
    }
    let mut by_ask: HashMap<&str, usize> = HashMap::new();
    for ask in a.asks.values().flatten() {
        let now = b.counts.get(&ask.asked).copied().unwrap_or(0);
        let n = ask.all.saturating_sub(now).min(ask.saved);
        let at = by_ask.entry(&ask.asked).or_default();
        *at = (*at).max(n);
    }
    by_ask.values().sum()
}

/// How much of a finding a run had: its count (times a prefix was listed, a
/// key read, requests throttled), else the requests it bears on.
pub fn count_of(o: &Observation) -> usize {
    // a connection opened for each request is there or not: its count is
    // the workload's (D-446)
    if o.phrases
        .first()
        .is_some_and(|p| crate::profile::kind_of_phrase(p.key) == "obs.connections")
    {
        return 1;
    }
    o.phrases
        .first()
        .and_then(|p| p.args.get("n"))
        .and_then(|n| n.as_ref().replace(',', "").parse().ok())
        .unwrap_or(o.impact)
}

/// The count from which two runs alike have a finding's count alike by its
/// first two digits ([`findings_of`]: what a program's noise is read from).
pub const COUNT_EXACT_UNDER: usize = 100;

/// How sure a count's move must be: one way, the chance of a move as large
/// by chance alone under one in twenty ([`count_moved`]).
pub const COUNT_SIGNIFICANCE: f64 = 0.05;

/// The one rule every count compared between runs is judged by (a
/// finding's count, a kind of failure's, in the fix loop and `run
/// --verdict`; a count a project wrote, `[check.findings]`, is a budget:
/// [`crate::program::known_moved`]): `now` (of a run of `of.1`
/// requests) against `was` (of `of.0`) moved only when it moved past chance
/// both as a count and relative to its run's requests (against the run's
/// other requests: `of.1 - now` and `of.0 - was`).
///
/// Each is an exact test of two Poisson counts, suited to small ones: given
/// `was + now` events, `now` is binomial with the share of the exposure the
/// later run had: one half as counts, `(of.1 - now) / (of.0 - was + of.1 -
/// now)` relative to the requests. A move counts when the chance of one as large or larger
/// that way is under [`COUNT_SIGNIFICANCE`] in both. So a run twice the
/// size with twice the failures has as many, and a fix that cuts the run's
/// requests does not make another finding's unchanged count "more"; one
/// failure more or less (0 → 1, 3 → 4) is chance; 0 → 5, 3 → 12 or
/// 10,000 → 10,400 moved. `of` none: as counts alone.
pub fn count_moved(was: usize, now: usize, of: Option<(usize, usize)>) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let direction = now.cmp(&was);
    if direction == Ordering::Equal {
        return Ordering::Equal;
    }
    let past = |share: f64| -> bool {
        // the chance of `now` or further from what `share` expects of it
        let k = (was + now) as u64;
        let tail = match direction {
            Ordering::Greater => binomial_tail(k, now as u64, share),
            _ => binomial_tail(k, was as u64, 1.0 - share),
        };
        tail < COUNT_SIGNIFICANCE
    };
    let as_counts = past(0.5);
    let as_shares = match of {
        Some((a, b)) => {
            // against the rest of each run: a count that is most of its run
            // is not held still by itself
            let (a, b) = (a.saturating_sub(was).max(1), b.saturating_sub(now).max(1));
            let share = b as f64 / (a + b) as f64;
            // moved the same way as a share of the run
            let rate = (now as f64 / b as f64).total_cmp(&(was as f64 / a as f64));
            rate == direction && past(share)
        }
        None => true,
    };
    if as_counts && as_shares {
        direction
    } else {
        Ordering::Equal
    }
}

/// The chance a binomial of `n` tries at `p` gives `k` or more.
fn binomial_tail(n: u64, k: u64, p: f64) -> f64 {
    if k == 0 {
        return 1.0;
    }
    if k > n || p <= 0.0 {
        return 0.0;
    }
    if p >= 1.0 {
        return 1.0;
    }
    // under the most likely count, at least about half: no move
    if (k as f64) <= n as f64 * p {
        return 1.0;
    }
    let (lp, lq) = (p.ln(), (1.0 - p).ln());
    let ln_choose = |i: u64| {
        ln_gamma(n as f64 + 1.0) - ln_gamma(i as f64 + 1.0) - ln_gamma((n - i) as f64 + 1.0)
    };
    // past the most likely count each term is smaller than the one before:
    // added up until they no longer tell
    let mut sum = 0.0;
    for i in k..=n {
        let term = (ln_choose(i) + i as f64 * lp + (n - i) as f64 * lq).exp();
        sum += term;
        if term < sum * 1e-12 {
            break;
        }
    }
    sum.min(1.0)
}

/// ln Γ(x) for x > 0 (Lanczos, g = 7: to fifteen digits).
fn ln_gamma(x: f64) -> f64 {
    const G: [f64; 9] = [
        0.999_999_999_999_809_9,
        676.520_368_121_885_1,
        -1_259.139_216_722_402_8,
        771.323_428_777_653_1,
        -176.615_029_162_140_6,
        12.507_343_278_686_905,
        -0.138_571_095_265_720_12,
        9.984_369_578_019_572e-6,
        1.505_632_735_149_311_6e-7,
    ];
    if x < 0.5 {
        let pi = std::f64::consts::PI;
        return (pi / (pi * x).sin()).ln() - ln_gamma(1.0 - x);
    }
    let x = x - 1.0;
    let mut a = G[0];
    let t = x + 7.5;
    for (i, g) in G.iter().enumerate().skip(1) {
        a += g / (x + i as f64);
    }
    0.5 * (2.0 * std::f64::consts::PI).ln() + (x + 0.5) * t.ln() - t + a.ln()
}

/// Where a finding in both runs stands by its counts: more, less or as much
/// ([`count_moved`], of each run's requests).
fn by_counts(was: usize, now: usize, of: (usize, usize)) -> State {
    match count_moved(was, now, Some(of)) {
        std::cmp::Ordering::Greater => State::More,
        std::cmp::Ordering::Less => State::Less,
        std::cmp::Ordering::Equal => State::Open,
    }
}

/// A run's findings at any threshold, looked up as a finding of the other
/// run is ([`Traces::of_finding`]): each made into what it is about once a
/// run, not once a finding.
struct Traces<'a> {
    run: &'a Run,
    /// By what each is about as it was (the first of two).
    literal: HashMap<String, &'a Observation>,
    /// By what each is about made stable: none where two read so.
    stable: HashMap<String, Option<&'a Observation>>,
}

impl<'a> Traces<'a> {
    fn of(run: &'a Run) -> Self {
        use crate::profile::{identity, literal_identity};
        let (mut literal, mut stable) = (HashMap::new(), HashMap::new());
        for t in run.traces.values() {
            literal.entry(literal_identity(t)).or_insert(t);
            stable
                .entry(identity(t))
                .and_modify(|one: &mut Option<&Observation>| *one = None)
                .or_insert(Some(t));
        }
        Traces {
            run,
            literal,
            stable,
        }
    }

    /// The trace that is `o` (of the other run, `id` its identity): by its
    /// identity; else, a run with no finding to name it after, by what it
    /// is about as it was (`b/t00/`); else by what it is about made stable,
    /// when `o` was named so and one alone reads so; else, one about its
    /// buckets, by a bucket in common ([`crate::profile::same_finding`]).
    fn of_finding(&self, id: &str, o: &Observation) -> Option<&'a Observation> {
        use crate::profile::{identity, literal_identity};
        if let Some(t) = self.run.traces.get(id) {
            return Some(t);
        }
        if let Some(t) = self.literal.get(&literal_identity(o)) {
            return Some(t);
        }
        let stable = identity(o);
        if stable == id
            && let Some(t) = self.stable.get(&stable).copied().flatten()
        {
            return Some(t);
        }
        // about its buckets, some of them the same: the one of its kind
        self.run
            .traces
            .iter()
            .filter(|(theirs, _)| crate::profile::same_finding(id, theirs))
            .min_by_key(|(theirs, _)| theirs.as_str())
            .map(|(_, t)| t)
    }
}

/// Each finding of either run, where it stands in `b` against `a`, by its
/// counts, over its threshold or under it: fixed (gone at any threshold),
/// less, new (none of it in `a`, at any threshold), more and open (as
/// much), in that order: a finding under its threshold in `a` and over it
/// in `b` is judged by its counts as any other. One of time alone
/// is judged by its requests: with about as many requests one after
/// another (a fifth either way), it is open, whatever its timing. Then each
/// kind of failure ([`crate::profile::error_class`]) whose count moved.
pub fn changes(a: &Run, b: &Run) -> Vec<FindingChange> {
    // a finding of `b` that `a` named otherwise is `a`'s
    let renamed: HashMap<String, String> = crate::profile::names_after(a, b).into_iter().collect();
    let named = |os: &[Observation]| -> BTreeMap<String, usize> {
        os.iter()
            .enumerate()
            .filter(|(_, o)| !o.identity.is_empty())
            .map(|(i, o)| (renamed.get(&o.identity).unwrap_or(&o.identity).clone(), i))
            .collect()
    };
    let (ia, ib) = (named(&a.observations), named(&b.observations));
    let (in_a, in_b) = (Traces::of(a), Traces::of(b));
    let change = |id: &str, state: State, now: &Observation, was: &Observation| FindingChange {
        identity: id.to_string(),
        state,
        level: now.level,
        text: now.text.clone(),
        phrases: now.phrases.clone(),
        was: (now.text != was.text).then(|| text_of(was)),
        counts: Some([count_of(was), count_of(now)]),
        predicted: Saving::predicted(now),
        saved_requests: None,
        saved: None,
        saved_text: None,
    };
    // each finding against the rest of each run, less what `a`'s other
    // findings' requests `b` no longer sends ([`gone_requests`]): a run
    // that shrank because those went away is no smaller workload to
    // weigh a finding's count against
    let all_gone = gone_requests(a, b);
    let of_for = |o: Option<&Observation>| {
        let own = o.and_then(|o| saved_requests(o, a, b)).unwrap_or(0);
        let others = all_gone.saturating_sub(own);
        (a.requests.saturating_sub(others).max(1), b.requests)
    };
    let mut out = Vec::new();
    for (id, &i) in &ia {
        let o = &a.observations[i];
        let left = ib
            .get(id)
            .map(|&j| &b.observations[j])
            .or_else(|| in_b.of_finding(id, o));
        let of = of_for(Some(o));
        let state = match (varying_count(o), left) {
            // requests one after another, or throttled: their count moves
            // with the timing and the store, and is there or not by chance
            // as much as by a fix: gone is fixed, and one there now is
            // open, only by the counts' rule ([`count_moved`])
            (Some(was), _) => {
                let now = left.map_or(0, |t| varying_count(t).unwrap_or_else(|| count_of(t)));
                match (count_moved(was, now, Some(of)), left) {
                    (std::cmp::Ordering::Greater, _) => State::More,
                    (std::cmp::Ordering::Less, None) => State::Fixed,
                    (std::cmp::Ordering::Less, Some(_)) => State::Less,
                    (std::cmp::Ordering::Equal, None) => continue,
                    (std::cmp::Ordering::Equal, Some(t)) => {
                        let mut c = change(id, State::Open, t, o);
                        c.was = None;
                        out.push(c);
                        continue;
                    }
                }
            }
            // by its counts, over its threshold or under it now: as much is open
            (None, None) => State::Fixed,
            (None, Some(t)) => by_counts(count_of(o), count_of(t), of),
        };
        if state != State::Fixed && state != State::Less {
            let t = left.unwrap_or(o);
            out.push(change(id, state, t, o));
            continue;
        }
        // less and still a finding: as it reads now. Only under its
        // threshold now (a trace, no finding of the run's): as the finding
        // read, not as what is left reads (three files written are no
        // finding to act on)
        let (text, phrases, was) = match left {
            Some(t) if ib.contains_key(id) => (t.text.clone(), t.phrases.clone(), Some(text_of(o))),
            _ => (o.text.clone(), o.phrases.clone(), None),
        };
        let mut c = FindingChange {
            identity: id.clone(),
            state,
            level: o.level,
            text,
            phrases,
            was,
            counts: Some([count_of(o), left.map_or(0, count_of)]),
            predicted: Saving::predicted(o),
            saved_requests: saved_requests(o, a, b),
            saved: None,
            saved_text: None,
        };
        say_saved(&mut c);
        out.push(c);
    }
    for (id, &j) in &ib {
        if ia.contains_key(id) {
            continue;
        }
        let now = &b.observations[j];
        // under its threshold before and over it now: by its counts, as
        // any other (6 then 6 is as much, not back)
        let of = of_for(None);
        let was = in_a.of_finding(id, now);
        let c = match (varying_count(now), was) {
            // one whose count moves with the timing: new only past chance
            // ([`count_moved`]), else open
            (Some(n), _) => {
                let before = was.map_or(0, |t| varying_count(t).unwrap_or_else(|| count_of(t)));
                let state = match (count_moved(before, n, Some(of)), was) {
                    (std::cmp::Ordering::Greater, None) => State::New,
                    (std::cmp::Ordering::Greater, Some(_)) => State::More,
                    (std::cmp::Ordering::Less, _) => State::Less,
                    (std::cmp::Ordering::Equal, _) => State::Open,
                };
                let mut c = change(id, state, now, was.unwrap_or(now));
                c.counts = Some([was.map_or(0, count_of), count_of(now)]);
                if was.is_none() {
                    c.was = None;
                }
                c
            }
            (None, Some(t)) => change(id, by_counts(count_of(t), count_of(now), of), now, t),
            (None, None) => {
                let mut c = change(id, State::New, now, now);
                c.counts = Some([0, count_of(now)]);
                c
            }
        };
        out.push(c);
    }
    credit(&mut out, a, b, &ia);
    out.extend(error_changes(a, b));
    // fixed first, then less, new, more, open; a run's own order
    // within each, failures last
    let rank = |c: &FindingChange| {
        let at = ib
            .get(&c.identity)
            .or_else(|| ia.get(&c.identity))
            .copied()
            .unwrap_or(usize::MAX);
        (c.state, at)
    };
    out.sort_by_key(rank);
    out
}

/// What each finding fixed or less saved, each request the later run no
/// longer sends credited once (36.0: a key read and checked 100 times then
/// once said 98 fewer for the key and 50 for its HEADs, 148 of 99):
///
/// - of an ask two findings name, the finding that saves more of it first
///   (the HEADs paired with a GET are `obs.headget`'s), a fixed finding
///   before one less, then the rest of what it fell by to the other;
/// - a finding less is credited its share of what its plan said, by the
///   requests it saved (one of time alone, by its requests one after
///   another the later run no longer sends that no other finding of the
///   two runs took away: requests gone with a HEAD before GET fixed are
///   that fix's, not a loop's less).
fn credit(out: &mut [FindingChange], a: &Run, b: &Run, ia: &BTreeMap<String, usize>) {
    let of = |c: &FindingChange| ia.get(&c.identity).map(|&i| &a.observations[i]);
    let done = |c: &FindingChange| matches!(c.state, State::Fixed | State::Less);
    if b.measured {
        // each ask: what the later run asks it less often, to share out
        let mut left: HashMap<&str, usize> = HashMap::new();
        let mut claims: Vec<(bool, usize, usize, &Ask)> = Vec::new();
        for (j, c) in out.iter().enumerate().filter(|(_, c)| done(c)) {
            let Some(asks) = of(c).and_then(|o| a.asks.get(&o.identity)) else {
                continue;
            };
            for ask in asks {
                let now = b.counts.get(&ask.asked).copied().unwrap_or(0);
                let fell = ask.all.saturating_sub(now);
                let at = left.entry(ask.asked.as_str()).or_insert(fell);
                *at = (*at).max(fell);
                claims.push((c.state != State::Fixed, usize::MAX - ask.saved, j, ask));
            }
        }
        claims.sort_by_key(|(less, more, j, _)| (*less, *more, *j));
        let mut got: HashMap<usize, usize> = HashMap::new();
        for (_, _, j, ask) in claims {
            let at = left.get_mut(ask.asked.as_str()).expect("an ask's");
            let take = ask.saved.min(*at);
            *at -= take;
            *got.entry(j).or_default() += take;
        }
        for (j, c) in out.iter_mut().enumerate() {
            if c.saved_requests.is_some() {
                c.saved_requests = Some(got.get(&j).copied().unwrap_or(0));
            }
        }
    }
    // what the other findings fixed or less take away, in the earlier run
    let gone_by = |me: &str| -> HashSet<u64> {
        out.iter()
            .filter(|c| done(c) && c.identity != me)
            .filter_map(of)
            .flat_map(|o| {
                let kept: HashSet<u64> = o.kept_ids.iter().copied().collect();
                o.saved_ids
                    .iter()
                    .copied()
                    .filter(move |id| !kept.contains(id))
            })
            .collect()
    };
    let shares: Vec<Option<f64>> = out
        .iter()
        .map(|c| {
            if c.state != State::Less {
                return None;
            }
            let o = of(c)?;
            if of_time(o) {
                let [was, now] = c.counts?;
                let others = gone_by(&c.identity);
                let theirs = o.timed_ids.iter().filter(|id| others.contains(id)).count();
                let own = was.saturating_sub(now).saturating_sub(theirs);
                Some(own as f64 / was.max(1) as f64)
            } else {
                let n = c.saved_requests?;
                (c.predicted.requests > 0).then_some(n as f64 / c.predicted.requests as f64)
            }
        })
        .collect();
    for (c, share) in out.iter_mut().zip(shares) {
        if let Some(share) = share {
            let share = share.clamp(0.0, 1.0);
            let r = |v: f64| (v * share * 10.0).round() / 10.0;
            c.predicted.ms = r(c.predicted.ms);
            c.predicted.low = r(c.predicted.low);
            c.predicted.high = r(c.predicted.high);
        }
        if done(c) {
            c.saved = None;
            c.saved_text = None;
            say_saved(c);
        }
    }
}

/// The kind a run's failures are said by, as a finding's identity begins.
pub const ERRORS: &str = "obs.errors";

/// Each kind of failure whose count moved between `a` and `b`
/// ([`count_moved`]): as a finding (`obs.errors|503 InternalError`), new,
/// fixed, more or less. Of the requests the program gave up on
/// ([`Run::error_classes`]): a 500 the SDK retried into a 200 is no failure
/// of the run's.
fn error_changes(a: &Run, b: &Run) -> Vec<FindingChange> {
    let classes: std::collections::BTreeSet<&String> = a
        .error_classes
        .keys()
        .chain(b.error_classes.keys())
        .collect();
    let mut out = Vec::new();
    for class in classes {
        let was = a.error_classes.get(class).copied().unwrap_or(0);
        let now = b.error_classes.get(class).copied().unwrap_or(0);
        // by the counts' one rule, of each run's requests: a failure or two
        // more or fewer is chance, nothing moved
        let state = match (by_counts(was, now, (a.requests, b.requests)), was, now) {
            (State::Open, ..) => continue,
            (State::More, 0, _) => State::New,
            (State::Less, _, 0) => State::Fixed,
            (moved, ..) => moved,
        };
        let said = |n: usize| {
            p(
                "obs.errors",
                &[
                    ("n", n.to_string()),
                    ("s", plural(n)),
                    ("class", class.clone()),
                ],
            )
        };
        // a fixed one reads as it was
        let phrase = said(if now == 0 { was } else { now });
        out.push(FindingChange {
            identity: format!("{ERRORS}|{class}"),
            state,
            level: "warn",
            text: phrase.en(),
            phrases: vec![phrase],
            was: (was > 0 && now > 0).then(|| {
                let w = said(was);
                FindingText {
                    text: w.en(),
                    phrases: vec![w],
                }
            }),
            counts: Some([was, now]),
            predicted: Saving::default(),
            saved_requests: None,
            saved: None,
            saved_text: None,
        });
    }
    out
}

/// A finding as a program keeps it, over its runs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tracked {
    /// Its kind (`obs.headget`).
    pub kind: String,
    /// As it last read, in English.
    pub text: String,
    /// `open`, `less` or `fixed`.
    pub state: State,
    /// The run it came to stand so in, by file name.
    pub since: String,
    pub predicted: Saving,
    /// The requests fixing it saved, measured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saved_requests: Option<usize>,
}

/// One of a program's last runs, as its noise is read from it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Recent {
    /// Its file name (its path, for a run written elsewhere with `-o`), and
    /// when it was recorded (RFC 3339).
    pub run: String,
    pub created: String,
    /// Its time as runs are compared by it ([`crate::profile::Run::program_ms`]:
    /// from its first request; before 37.0, kept with no `cwd`, from its
    /// program's start).
    pub wall_ms: f64,
    /// Its command and its findings with their counts, hashed: runs alike
    /// in these differ in time by noise alone.
    pub findings: String,
    /// The folder it ran in (37.0): another folder's runs are no noise of
    /// this one's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    /// Limited by its client's concurrency, what it was offered
    /// ([`crate::pool::Tried`]): what the program's next run is judged
    /// against (39.0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pool: Option<crate::pool::Tried>,
}

/// What a run's [`Recent::findings`] are: its command and each finding's
/// identity and count, hashed (FNV-1a). A finding whose count moves with
/// the timing ([`varying_count`]: throttled) by its identity alone: two
/// runs of one program differ in it by noise; one of the run's timing alone
/// (requests one after another) not at all.
/// A count of [`COUNT_EXACT_UNDER`] or more by its first two digits
/// (10,003 as 10,000): a count that large moves by a retry or a page with
/// no fix between the runs.
pub fn findings_of(command: Option<&str>, found: &[Observation]) -> String {
    let mut each: Vec<String> = found
        .iter()
        // (one of the run's timing alone, there or not by its timing near
        // its threshold, is none: 38.0, the band of a program whose runs
        // had it every other run never formed)
        .filter(|o| !o.identity.is_empty() && !crate::program::by_time_alone(o))
        .map(|o| match varying_count(o) {
            Some(_) => o.identity.clone(),
            None => format!("{}={}", o.identity, leading(count_of(o))),
        })
        .collect();
    each.sort_unstable();
    let mut h: u64 = 0xcbf29ce484222325;
    for b in command
        .unwrap_or("")
        .bytes()
        .chain([0])
        .chain(each.join("\n").into_bytes())
    {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

/// A count as two runs alike have it ([`findings_of`]): as it is under
/// [`COUNT_EXACT_UNDER`], its first two digits from there.
fn leading(n: usize) -> usize {
    let mut unit = 1;
    while n / unit >= COUNT_EXACT_UNDER {
        unit *= 10;
    }
    n / unit * unit
}

/// A program's findings over its runs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Program {
    /// The newest run taken in: when it was recorded (RFC 3339) and its file
    /// name. An older run shown again changes nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last: Option<(String, String)>,
    #[serde(default)]
    pub findings: BTreeMap<String, Tracked>,
    /// The rules of identity its findings were kept by
    /// ([`crate::profile::IDENTITY_RULES`]; none written: 19.0's, 1).
    #[serde(default = "first_rules")]
    pub rules: u32,
    /// Its last runs, oldest first ([`NOISE_RUNS`] and one more): what its
    /// noise is read from ([`noise_ms`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recent: Vec<Recent>,
    /// The findings of its newest run's timing alone (requests one after
    /// another), by identity: what its next run finds down to half their
    /// threshold ([`crate::run::RunHeader::held_findings`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub timed: Vec<String>,
}

fn first_rules() -> u32 {
    1
}

impl Default for Program {
    fn default() -> Self {
        Program {
            last: None,
            findings: BTreeMap::new(),
            rules: crate::profile::IDENTITY_RULES,
            recent: Vec::new(),
            timed: Vec::new(),
        }
    }
}

impl Program {
    /// A finding the program keeps as still there (not fixed) that the run
    /// before (`a`) had only under its threshold and `b` has at none is
    /// fixed: gone at any threshold. ([`changes`] goes through `a`'s
    /// findings over their threshold; 24.0 said nothing of this one and
    /// kept it less.)
    pub fn mark_gone(&self, changes: &mut Vec<FindingChange>, a: &Run, b: &Run) {
        let said: HashSet<&str> = changes.iter().map(|c| c.identity.as_str()).collect();
        let in_b =
            |id: &str| b.traces.contains_key(id) || b.observations.iter().any(|o| o.identity == id);
        let gone: Vec<FindingChange> = self
            .findings
            .iter()
            .filter(|(id, t)| {
                !matches!(t.state, State::Fixed | State::Gone) && !said.contains(id.as_str())
            })
            .filter(|(id, _)| !in_b(id) && !a.observations.iter().any(|o| &o.identity == *id))
            .filter_map(|(id, _)| {
                let was = a.traces.get(id)?;
                Some(FindingChange {
                    identity: id.clone(),
                    state: State::Fixed,
                    level: was.level,
                    text: was.text.clone(),
                    phrases: was.phrases.clone(),
                    was: None,
                    counts: Some([count_of(was), 0]),
                    predicted: Saving::predicted(was),
                    saved_requests: None,
                    saved: None,
                    saved_text: None,
                })
            })
            .collect();
        if gone.is_empty() {
            return;
        }
        changes.extend(gone);
        // fixed first, as [`changes`] orders them (a stable sort: each
        // state's own order kept)
        changes.sort_by_key(|c| c.state);
    }

    /// The time each finding fixed or less was predicted to save, as the
    /// program's plan said it when it was last found (its findings ranked:
    /// the run before is read for its findings alone, never ranked again).
    pub fn predict(&self, changes: &mut [FindingChange]) {
        // (one less is credited its share of the run's own figure: [`credit`])
        for c in changes.iter_mut().filter(|c| c.state == State::Fixed) {
            if let Some(t) = self.findings.get(&c.identity)
                && t.predicted.ms > c.predicted.ms
            {
                c.predicted.ms = t.predicted.ms;
                (c.predicted.low, c.predicted.high) = (t.predicted.low, t.predicted.high);
                if c.saved.is_some() || c.saved_requests.is_some() {
                    c.saved = None;
                    c.saved_text = None;
                    say_saved(c);
                }
            }
        }
    }

    /// Keeps `r` among the program's last runs (once, in the order they
    /// were recorded, the last [`NOISE_RUNS`] and one more). Whether that
    /// changed them.
    fn keep_recent(&mut self, r: Recent) -> bool {
        if self.recent.iter().any(|k| k == &r) {
            return false;
        }
        self.recent.retain(|k| k.run != r.run);
        self.recent.push(r);
        self.recent.sort_by(|a, b| a.created.cmp(&b.created));
        let over = self.recent.len().saturating_sub(NOISE_RUNS + 1);
        self.recent.drain(..over);
        true
    }

    /// Takes a run in (`run` its file name, `created` when it was
    /// recorded, `recent` its wall time and findings as its noise is read):
    /// its findings open, and those the change says are fixed or less, so.
    /// False, and nothing changed, for a run no newer than the last taken
    /// in that adds nothing.
    pub fn take(
        &mut self,
        run: &str,
        created: &str,
        found: &[Observation],
        changes: &[FindingChange],
        recent: Option<Recent>,
    ) -> bool {
        let kept = recent.is_some_and(|r| self.keep_recent(r));
        // RFC 3339 of one offset (UTC) orders as text. A run older than the
        // last taken in (runs at once, ending out of order) adds what is
        // not kept yet, and changes nothing a later run said
        let late = self
            .last
            .as_ref()
            .is_some_and(|(at, _)| at.as_str() >= created);
        let tracked = |kind: String, text: &str, predicted: Saving| Tracked {
            kind,
            text: text.to_string(),
            state: State::Open,
            since: run.to_string(),
            predicted,
            saved_requests: None,
        };
        let said: HashMap<&str, State> = changes
            .iter()
            .map(|c| (c.identity.as_str(), c.state))
            .collect();
        let mut took = false;
        for o in found.iter().filter(|o| !o.identity.is_empty()) {
            if late && self.findings.contains_key(&o.identity) {
                continue;
            }
            took = true;
            let kind = o.phrases.first().map_or("", |p| p.key).to_string();
            let t = self
                .findings
                .entry(o.identity.clone())
                .or_insert_with(|| tracked(kind, &o.text, Saving::predicted(o)));
            let now = match said.get(o.identity.as_str()) {
                Some(State::Less) => State::Less,
                _ => State::Open,
            };
            if now != t.state {
                t.state = now;
                t.since = run.to_string();
                t.saved_requests = None;
            }
            t.text = o.text.clone();
            t.predicted = Saving::predicted(o);
        }
        for c in changes.iter().filter(|c| {
            matches!(c.state, State::Fixed | State::Less) && !c.identity.starts_with(ERRORS)
        }) {
            if late && self.findings.contains_key(&c.identity) {
                continue;
            }
            took = true;
            let kind = c.phrases.first().map_or("", |p| p.key).to_string();
            let t = self
                .findings
                .entry(c.identity.clone())
                .or_insert_with(|| tracked(kind, &c.text, c.predicted));
            if t.state != c.state {
                t.since = run.to_string();
            }
            t.state = c.state;
            t.text = c.text.clone();
            t.predicted = c.predicted;
            t.saved_requests = c.saved_requests;
        }
        if late {
            return took || kept;
        }
        self.last = Some((created.to_string(), run.to_string()));
        self.timed = found
            .iter()
            .filter(|o| crate::program::by_time_alone(o) && !o.identity.is_empty())
            .map(|o| o.identity.clone())
            .collect();
        true
    }

    /// The findings kept under older rules of identity, made again by
    /// these ([`crate::profile::IDENTITY_RULES`], [`crate::profile::by_rules`]):
    /// what each is about made [`crate::profile::stable`] again, a bucket's
    /// kinds' about their bucket. Findings that become one, were told
    /// apart by rank (`#2`), or were about several buckets and named none
    /// (`obs.small|/`), are let go: what told them apart is not kept. How
    /// many were let go.
    pub fn rekey(&mut self) -> usize {
        use crate::profile::{IDENTITY_RULES, by_rules};
        if self.rules >= IDENTITY_RULES {
            return 0;
        }
        self.rules = IDENTITY_RULES;
        // (their findings were hashed by the older rules)
        self.recent.clear();
        let mut by: BTreeMap<String, Vec<(String, Tracked)>> = BTreeMap::new();
        for (id, t) in std::mem::take(&mut self.findings) {
            // `#2` of an older run's rank
            let base = match id.rsplit_once('#') {
                Some((b, n)) if !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()) => b,
                _ => id.as_str(),
            };
            by.entry(by_rules(base)).or_default().push((id, t));
        }
        let mut dropped = 0;
        // (several buckets' `/` of rules 5 names none of them: let go, and
        // kept again by its buckets with the next run)
        by.retain(|id, same| {
            // (and rules 6's one finding of all requests one after another:
            // each loop is kept again by its own with the next run)
            let gone = crate::profile::of_no_bucket(id) || id == "obs.serial|";
            if gone {
                dropped += same.len();
            }
            !gone
        });
        for (id, mut same) in by {
            if same.len() == 1 {
                let (_, t) = same.pop().expect("one");
                self.findings.insert(id, t);
            } else {
                dropped += same.len();
            }
        }
        dropped
    }
}

/// The folder a run's program keeps its state in: the run's own, as its
/// verdicts and its baseline are kept (its index).
pub fn folder_of(run: &Path) -> PathBuf {
    run.parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .to_path_buf()
}

/// What a program's run is held to, read as it begins, by `sonde run` and
/// the app's Run alike (40.0: the app's held nothing, and identical runs
/// flipped): the findings of its timing alone its run before had
/// ([`RunHeader::held_findings`]) and what its newest run limited by its
/// client's pool was offered ([`RunHeader::pool_before`]), from the first
/// of `folders` that keeps the program. Written in the header once, so the
/// run says the same whenever it is read. A trial's run, and a run of no
/// program, is held to nothing.
pub fn hold(header: &mut RunHeader, folders: &[&Path]) {
    if header.trial_of.is_some() {
        return;
    }
    let Some(key) = crate::program::key_of(header) else {
        return;
    };
    if let Some(p) = folders.iter().find_map(|d| read(d).remove(&key)) {
        // the newest of its runs that queued for its pool: one between
        // that read otherwise lets go of nothing
        header.pool_before = p.recent.iter().rev().find_map(|r| r.pool.clone());
        header.held_findings = p.timed;
    }
}

/// Every program's findings, as the folder's index keeps them, those kept
/// under older rules of identity made again ([`Program::rekey`]). One that
/// does not read is no program's.
pub fn read(dir: &Path) -> BTreeMap<String, Program> {
    programs_of(&crate::index::of(dir).folder.findings)
}

fn programs_of(kept: &BTreeMap<String, serde_json::Value>) -> BTreeMap<String, Program> {
    kept.iter()
        .filter_map(|(k, v)| {
            let mut p: Program = serde_json::from_value(v.clone()).ok()?;
            p.rekey();
            Some((k.clone(), p))
        })
        .collect()
}

/// The exit code a run failed with, as its folder's index keeps it (`sonde
/// run` and the app keep it when the program ends): none when it exited 0
/// or it is not known.
pub fn failed(run: &Path) -> Option<i32> {
    crate::index::get(run).exit.filter(|x| *x != 0)
}

/// What a run that did not end whole is, said.
pub const INCOMPLETE: &str =
    "incomplete (sonde was stopped as it recorded it, or requests were not written)";

/// Whether a run did not end whole ([`RunHeader::incomplete`]: sonde was
/// stopped as it recorded it, or it lost requests): it is compared with
/// nothing, and nothing is compared with it, as a run that failed.
pub fn incomplete(run: &Path) -> bool {
    crate::run::read_header(run).is_some_and(|h| h.incomplete)
}

/// Why a run is no run to compare with, when it is not (it failed, or is
/// [`incomplete`]).
pub fn unfit(run: &Path) -> Option<String> {
    if incomplete(run) {
        return Some(format!("is {INCOMPLETE}"));
    }
    if let Some(x) = failed(run) {
        return Some(format!("failed (exit {x})"));
    }
    all_failed(run).then(|| "had every request fail".to_string())
}

/// Whether a run recorded no request: nothing reached sonde (the program
/// sent its requests elsewhere, or none). It is compared with nothing, as
/// a run that failed is not: what did not reach sonde is not fixed.
pub fn empty(run: &Path) -> bool {
    crate::summary::counted(run).is_some_and(|c| c.requests == 0)
}

/// Whether every request a run recorded failed (lookups that found nothing
/// are no failure): it did nothing, so it is no fix and no regression, and
/// is compared with nothing, as a run that recorded none (41.0: a program
/// that caught its errors read "better" once its store went away).
pub fn all_failed(run: &Path) -> bool {
    crate::summary::counted(run).is_some_and(|c| c.requests > 0 && c.errors == c.requests)
}

/// Whether a run is a trial's clean run (`tried`, or kept with trials)
/// of another command than `command`'s: no run of the program as it runs
/// (`sonde run --trial -- etl.py 40` of a program run as `etl.py`), never
/// the run another is compared with, and itself compared with none.
pub fn tried_otherwise(path: &Path, tried: bool, own: Option<&str>, command: Option<&str>) -> bool {
    (tried || !crate::trial::load(path).is_empty())
        && crate::program::command_change(own, command).is_some()
}

/// Whether a run being tried (`sonde run --trial`: `path`, `header`) is of
/// another command than its program's run before it ([`tried_otherwise`]):
/// it is compared with none, and is not the program's newest.
pub fn tried_apart(path: &Path, header: &RunHeader) -> bool {
    let Some(key) = crate::program::key_of(header) else {
        return false;
    };
    let command = header.command.as_deref();
    previous_run(&folder_of(path), &key, header, path)
        .and_then(|p| crate::run::read_header(&p))
        .is_some_and(|h| tried_otherwise(path, true, command, h.command.as_deref()))
}

/// The runs of program `key` recorded before the run of `header`, in the
/// folder it ran in (37.0: in any, so an agent's `etl.py` was compared with
/// another session's), in `dir` or written elsewhere and listed with it
/// (`-o`: [`crate::index::elsewhere`]) or beside the run (`not`'s folder),
/// not `not` (the run itself), the newest first, that did not fail, recorded
/// requests ([`empty`]) and are no trial of another command than its own
/// ([`tried_otherwise`]): what a run is compared with.
fn earlier_runs<'a>(
    dir: &Path,
    key: &'a str,
    header: &'a RunHeader,
    not: &Path,
) -> impl Iterator<Item = (PathBuf, RunHeader)> + 'a {
    let (created, command) = (header.created, header.command.as_deref());
    let cwd = header.cwd.as_deref();
    // and those beside the run itself (`-o`), whatever data directory
    // recorded them: an agent's sandbox with a HOME of its own finds the run
    // before where it wrote it (36.0)
    let beside = folder_of(not);
    let canon = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let beside = (canon(&beside) != canon(dir)).then_some(beside);
    let not = not.canonicalize().ok();
    let mut seen: std::collections::HashSet<PathBuf> = Default::default();
    let there = std::fs::read_dir(dir)
        .into_iter()
        .chain(beside.and_then(|b| std::fs::read_dir(b).ok()))
        .flatten()
        .flatten()
        .map(|e| e.path())
        .chain(crate::index::elsewhere(dir))
        .filter(|p| p.extension().and_then(|x| x.to_str()) == Some("sonde"))
        .collect();
    let mut runs = crate::run::read_headers(there)
        .into_iter()
        .filter(|(_, h)| {
            h.is_recording()
                && !h.incomplete
                && h.created < created
                && same_folder(cwd, h.cwd.as_deref())
                && crate::program::key_of(h).as_deref() == Some(key)
        })
        // (where a file really is, asked of the few left, not of the thousands)
        .filter(|(p, _)| {
            let is = canon(p);
            Some(&is) != not.as_ref() && seen.insert(is)
        })
        .collect::<Vec<_>>();
    // the newest first: one that failed or is empty is passed over
    runs.sort_by_key(|(_, h)| std::cmp::Reverse(h.created));
    runs.into_iter().filter(move |(p, h)| {
        failed(p).is_none()
            && !empty(p)
            && !all_failed(p)
            && !tried_otherwise(p, false, h.command.as_deref(), command)
    })
}

/// The run of program `key` recorded last before the run of `header`
/// (`not`), in `dir`, of those [`earlier_runs`] gives: what a run is
/// compared with when none is named (`run --since`).
pub fn previous_run(dir: &Path, key: &str, header: &RunHeader, not: &Path) -> Option<PathBuf> {
    earlier_runs(dir, key, header, not).next().map(|(p, _)| p)
}

/// Whether two runs ran in one folder, as far as both say it (a run of
/// before 9.0 says none).
pub fn same_folder(a: Option<&str>, b: Option<&str>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => a == b,
        _ => true,
    }
}

/// How many earlier runs a program's noise is read from, at most.
pub const NOISE_RUNS: usize = 5;

/// How much a program's wall time varies run to run, in ms, before run
/// `not` (recorded at `created`): of its runs before it, the newest and
/// those just before it alike in command and findings (each identity
/// with its count: no fix between them), [`NOISE_RUNS`] at most, the band
/// two of them differ within ([`spread_ms`]). A fix between two runs is not
/// noise. None with fewer than two such runs: no band is known.
pub fn noise_ms(program: &Program, created: &str, not: &str, cwd: Option<&str>) -> Option<f64> {
    noise_of(program, created, not, cwd).map(|(band, _)| band)
}

/// [`noise_ms`], with how many runs the band is read from: a band of two
/// runs is the room of one ([`spread_ms`]), and says little of a third.
pub fn noise_of(
    program: &Program,
    created: &str,
    not: &str,
    cwd: Option<&str>,
) -> Option<(f64, usize)> {
    let mut earlier = program
        .recent
        .iter()
        .rev()
        .filter(|r| r.created.as_str() < created && r.run != not)
        // (another folder's runs of a program of the same name are
        // another program's noise)
        .filter(|r| same_folder(cwd, r.cwd.as_deref()))
        // (a run of a known folder kept with none was kept before 37.0,
        // its time from its program's start: not the time it is compared
        // by now, from its first request, and a cold start apart)
        .filter(|r| cwd.is_none() || r.cwd.is_some());
    let first = earlier.next()?;
    let walls: Vec<f64> = std::iter::once(first)
        .chain(earlier.take_while(|r| r.findings == first.findings))
        .take(NOISE_RUNS)
        .map(|r| r.wall_ms)
        .collect();
    let walls = steady(&walls);
    spread_ms(walls).map(|band| (band, walls.len()))
}

/// Of a program's times, newest first, those one band is read from: where
/// they stepped (all the newer clear of the older, by what a verdict asks
/// of the older's band), the two sides are two speeds, not one's noise. The
/// newer side when it has two runs, else the older: a run that said worse
/// once does not widen the band until its fix says nothing (41.0: 0.5 s,
/// 1.5 s, 0.5 s was worse, then same).
fn steady(walls: &[f64]) -> &[f64] {
    let ends = |w: &[f64]| {
        w.iter()
            .fold((f64::MAX, f64::MIN), |(lo, hi), t| (lo.min(*t), hi.max(*t)))
    };
    // (of two, which is noise and which a step is not told but where one is
    // twice the other, past the room of one: 739 ms then 1.14 s was noise)
    if let [newer, older] = walls
        && newer.max(*older) > 2.0 * newer.min(*older)
        && (newer - older).abs()
            > CLEAR_PAST_ROOM
                * crate::program::timing_room(*older, crate::program::DEFAULT_TOLERANCE)
    {
        return &walls[1..];
    }
    for at in 1..walls.len().saturating_sub(1) {
        let (newer, older) = walls.split_at(at);
        let clear = if older.len() >= BAND_RUNS {
            CLEAR_PAST_BAND
        } else {
            CLEAR_PAST_ROOM
        };
        let ((a_lo, a_hi), (b_lo, b_hi)) = (ends(newer), ends(older));
        let apart = (a_lo - b_hi).max(b_lo - a_hi);
        if spread_ms(older).is_some_and(|band| apart > clear * band) {
            return if newer.len() >= 2 { newer } else { older };
        }
    }
    walls
}

/// The band two runs of one program differ within by noise alone, 19 times
/// in 20, read from a few of its `times` (ms, in any order): the one
/// estimate of a program's spread. Their range says how far apart runs
/// fall: over the range a normal sample of their number has (1.128 of two,
/// 1.693 of three, 2.059 of four, 2.326 of five, 2.534 of six) it is one
/// run's deviation, and two runs differ by less than 2.77 of those (1.96 ×
/// √2) 19 times in 20. So a time drifting up evenly over five runs (4 ×
/// 10 ms) has a band of 48 ms, not the 10 ms between two neighbours.
///
/// - One time, or none: no band is known.
/// - Two: 2.46 × their difference, and never under what `sonde check`
///   allows a timing over its baseline on one run's word
///   ([`crate::program::timing_room`] of their median: a tenth and 50 ms).
///   Two runs a millisecond apart say little of the third.
/// - Three or more: 1.64, 1.35, 1.19, 1.09 × their range, never under
///   half that room. More runs say the spread more surely, never that it
///   is less than three said it might be: a program's runs alike to the
///   millisecond are not a band of nothing.
pub fn spread_ms(times: &[f64]) -> Option<f64> {
    /// The mean range of a normal sample of 2..=6, in deviations.
    const RANGE_OF: [f64; 5] = [1.128, 1.693, 2.059, 2.326, 2.534];
    /// The difference of two runs, in one run's deviations, 19 times in 20.
    const TWO_RUNS: f64 = 1.96 * std::f64::consts::SQRT_2;
    let n = times.len();
    if n < 2 || times.iter().any(|t| !t.is_finite()) {
        return None;
    }
    let mut sorted = times.to_vec();
    sorted.sort_by(f64::total_cmp);
    let range = sorted[n - 1] - sorted[0];
    let band = TWO_RUNS * range / RANGE_OF[n.min(RANGE_OF.len() + 1) - 2];
    let median = (sorted[(n - 1) / 2] + sorted[n / 2]) / 2.0;
    let room = crate::program::timing_room(median, crate::program::DEFAULT_TOLERANCE);
    let least = if n == 2 { room } else { room / 2.0 };
    Some((band.max(least) * 10.0).round() / 10.0)
}

/// What `run --verdict` exits with when the program itself failed (exited
/// other than 0): no verdict is read of a run that failed, and its own
/// code (1 would read as "worse") is `show -f json`'s `run.exitCode`
/// (docs/cli.md#exit-codes). 36.0; it exited with the program's code.
pub const PROGRAM_FAILED: i32 = 6;

/// A run against the program's run before, in a word: what `run --verdict`
/// exits with and `since.verdict` says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Verdict {
    /// A finding fixed or less, or the time down past the program's noise;
    /// nothing worse.
    Better,
    /// Every finding as it was, the time within noise or not known to move.
    Same,
    /// A finding new or more (a kind of failure too), or the time up past
    /// the noise.
    Worse,
    /// Not compared: a first run, a run that failed or recorded nothing, a
    /// command or a workload that changed, objects it left before gone with
    /// nothing in their place.
    Unclear,
}

impl Verdict {
    pub fn label(self) -> &'static str {
        match self {
            Verdict::Better => "better",
            Verdict::Same => "same",
            Verdict::Worse => "worse",
            Verdict::Unclear => "unclear",
        }
    }

    /// The exit code `run --verdict` gives it: 0 better, 1 worse (as a
    /// failed `check`), 3 the same, 5 not told (docs/cli.md#exit-codes).
    pub fn exit_code(self) -> i32 {
        match self {
            Verdict::Better => 0,
            Verdict::Worse => 1,
            Verdict::Same => 3,
            Verdict::Unclear => 5,
        }
    }
}

/// The band a run's wall time is judged against, in ms: the program's
/// noise ([`noise_ms`]) when its runs say it, else, with one run before
/// (no band known yet), the room `sonde check` allows a timing over its
/// baseline on one run's word ([`crate::program::timing_room`] of the run
/// before's time: a tenth and 50 ms). A run 298 ms then 3.54 s is slower,
/// band or none.
pub fn band_ms(c: &RunChange) -> f64 {
    c.noise_ms.unwrap_or_else(|| {
        crate::program::timing_room(
            c.wall_ms.0,
            c.tolerance.unwrap_or(crate::program::DEFAULT_TOLERANCE),
        )
    })
}

/// How the run's wall time moved against the run before, past its band
/// ([`band_ms`]): none within it.
pub fn time_moved(c: &RunChange) -> Option<std::cmp::Ordering> {
    let gap = time_gap(c);
    (gap.abs() > band_ms(c)).then(|| gap.total_cmp(&0.0))
}

/// How far the run's wall time is from the run before's, in ms (above 0:
/// longer): of a run made again to confirm its time ([`on_time_alone`]),
/// the nearest of them, and nothing where the run before's lies between. A
/// burst of another program's work lengthens one run, seldom the next too.
pub fn time_gap(c: &RunChange) -> f64 {
    let (before, now) = c.wall_ms;
    let again = c.again_ms.unwrap_or(now);
    let (lo, hi) = (now.min(again), now.max(again));
    if lo > before {
        lo - before
    } else if hi < before {
        hi - before
    } else {
        0.0
    }
}

/// The run before is compared by its own time run again, where it was: the
/// time its verdict went by.
pub fn as_confirmed(c: &mut RunChange, before: Option<f64>, now: Option<f64>) {
    if let Some(ms) = before {
        c.wall_ms.0 = ms;
    }
    c.again_ms = now;
}

/// Whether what a run's verdict says rests on its time alone, so that the
/// program run again could say otherwise (`run --verdict` does then): its
/// time moved past its band, clearly or not, with no finding that says as
/// much.
pub fn on_time_alone(s: &SinceLast) -> bool {
    let Some(c) = &s.change else { return false };
    if time_moved(c).is_none() {
        return false;
    }
    // as it would be judged with its time the run before's
    let mut still = s.clone();
    let of = still.change.as_mut().expect("compared");
    of.wall_ms.1 = of.wall_ms.0;
    of.again_ms = None;
    verdict(Some(&still)) != verdict(Some(s))
}

/// Of a run's times run again, the one nearest the run before it: what
/// [`time_gap`] judges by.
pub fn nearer(c: &RunChange, ms: f64) -> f64 {
    match c.again_ms {
        None => ms,
        Some(was) if time_gap(c) < 0.0 => ms.max(was),
        Some(was) => ms.min(was),
    }
}

/// Whether a program run once more did other work than the run it is to
/// confirm: a request in ten more or fewer, and more than two.
pub fn another_run(was: usize, again: usize) -> bool {
    let apart = was.abs_diff(again);
    apart > 2 && apart * 10 > was
}

/// The time the run in `path` took run once more to confirm it, if it was.
pub fn again_of(path: &Path) -> Option<f64> {
    crate::index::get(path).again_ms
}

/// How many of a program's runs its band must be read from for the time
/// alone to say worse or better past [`CLEAR_PAST_BAND`] of it: two runs'
/// band is the room of one, and the range of two says little of a third.
pub const BAND_RUNS: usize = 3;

/// How far past its band ([`band_ms`]) a run's time must move for the time
/// alone to say worse or better, the band read from [`BAND_RUNS`] runs or
/// more: half as much again. A band of five runs is the 95% of two runs'
/// difference; a time 1.5× past it is a 1-in-1000 move by noise alone,
/// where one just past it was 1 in 20, and a run again every 13 said worse
/// of the same code (38.0).
pub const CLEAR_PAST_BAND: f64 = 1.5;

/// [`CLEAR_PAST_BAND`] of a band read from fewer than [`BAND_RUNS`] runs
/// (none: the room of one run before): three times it. A run 298 ms then
/// 3.54 s is slower, band or none; 470 ms then 368 ms is not told.
pub const CLEAR_PAST_ROOM: f64 = 3.0;

/// How far a run's time must move for the time alone to say worse or
/// better: past [`CLEAR_PAST_BAND`] of its band when [`BAND_RUNS`] runs or
/// more say it, else past [`CLEAR_PAST_ROOM`] of it.
pub fn clear_ms(c: &RunChange) -> f64 {
    let sure = c.noise_ms.is_some() && c.noise_runs.unwrap_or(0) >= BAND_RUNS;
    band_ms(c)
        * if sure {
            CLEAR_PAST_BAND
        } else {
            CLEAR_PAST_ROOM
        }
}

/// How the run's wall time moved against the run before past a clear
/// margin of its band ([`clear_ms`]): none short of it.
pub fn time_clearly(c: &RunChange) -> Option<std::cmp::Ordering> {
    let gap = time_gap(c);
    (gap.abs() > clear_ms(c)).then(|| gap.total_cmp(&0.0))
}

/// The verdict of a run against the program's run before ([`Verdict`]):
/// by its findings' states, then by its time against its band
/// ([`band_ms`]: the program's noise, else the room `check` allows). Worse
/// wins over better: a fix that adds a finding is no fix yet. A run slower
/// past its band is never better. The time alone says worse or better only
/// past a clear margin of its band ([`time_clearly`]: half as much again,
/// three times a band of fewer than [`BAND_RUNS`] runs); past the band and
/// short of that, it is unclear: run it again (38.0: 3 runs in 40 of the
/// same code said worse).
///
/// A finding there before and after, more or less of it, says worse or
/// better only when the run's requests moved the same way: a count that
/// moved with the timing alone (requests one after another, as a pool's
/// threads fell) is no fix and no regression (37.0: the verdict flipped
/// between two runs of the same code). Two programs' runs are not judged.
pub fn verdict(s: Option<&SinceLast>) -> Verdict {
    let Some(s) = s else {
        return Verdict::Unclear;
    };
    let Some(c) = s
        .change
        .as_ref()
        .filter(|_| s.failed.is_none() && !s.empty && !s.all_failed && !s.incomplete)
    else {
        return Verdict::Unclear;
    };
    if s.previous.is_none()
        || !c.same_program
        || c.command_changed.is_some()
        || c.workload_changed.is_some()
        || c.lost().is_some()
    {
        return Verdict::Unclear;
    }
    use std::cmp::Ordering::{Greater, Less};
    // a client's pool too small is the run's timing near its threshold
    // always, its fix a larger pool: the time says whether it worked, not
    // the finding coming or going (39.0: identical runs said worse, then
    // better)
    let any = |states: &[State]| {
        s.findings.iter().any(|f| {
            states.contains(&f.state)
                && crate::profile::kind_of(&f.identity) != crate::pool::IDENTITY
        })
    };
    let (moved, clearly) = (time_moved(c), time_clearly(c));
    let (before, after) = c.requests;
    let fixed = any(&[State::Fixed]) || (any(&[State::Less]) && after < before);
    if any(&[State::New]) || (any(&[State::More]) && after > before) {
        Verdict::Worse
    } else if moved == Some(Greater) {
        // slower past the band: worse only past a clear margin of it
        if clearly == Some(Greater) {
            Verdict::Worse
        } else {
            Verdict::Unclear
        }
    } else if fixed || clearly == Some(Less) {
        Verdict::Better
    } else if moved == Some(Less) {
        Verdict::Unclear
    } else {
        Verdict::Same
    }
}

/// Why a verdict is unclear when its run is compared (`Some`): another
/// program's run, the command changed or the workload grew or shrank (what
/// [`verdict`] does not judge), else its time moved past its band but not
/// clearly ([`time_clearly`]), the findings saying fixed or nothing; none
/// otherwise. Never "run it again" of a changed command: the same command
/// again is told (38.0: an agent looped on it).
pub fn unclear_why(s: &SinceLast) -> Option<String> {
    // the run asked to compare with is none to compare with (39.0: a killed
    // run before read "better")
    if let (None, Some(p), None, false, false, false) = (
        &s.change,
        &s.previous,
        s.failed,
        s.empty,
        s.all_failed,
        s.incomplete,
    ) && let Some(why) = unfit(Path::new(p))
    {
        return Some(format!(
            "the run asked to compare with {why}: compared with none; without --since, the run before that ended whole is"
        ));
    }
    if s.incomplete {
        return Some(match s.change {
            None => format!("the run is {INCOMPLETE}: not compared"),
            Some(_) => format!("a run compared is {INCOMPLETE}: no verdict is read"),
        });
    }
    // it did nothing: no fix, no regression (41.0: "better" once its store
    // went away)
    if s.all_failed {
        return Some(match s.change {
            None => "every request failed: the run did nothing, so it is not compared, and the next run is compared with the one before it".into(),
            Some(_) => "every request of a run compared failed: it did nothing, so no verdict is read".into(),
        });
    }
    let c = s.change.as_ref()?;
    if verdict(Some(s)) != Verdict::Unclear || s.previous.is_none() {
        return None;
    }
    if s.failed.is_some() || s.empty {
        return None;
    }
    if !c.same_program {
        return Some(
            "the run before is another program's: two programs' runs are not judged".into(),
        );
    }
    if let Some(why) = c.uncounted(true)
        && c.command_changed.is_none()
        && c.workload_changed.is_none()
    {
        return Some(format!(
            "{why}: less work, or output lost; check what it wrote (the next run of this one is told against this run)"
        ));
    }
    if let Some(why) = c.uncounted(true) {
        return Some(format!(
            "{why}: a verdict compares runs of one command and workload; the next run of this one is told against this run"
        ));
    }
    let moved = time_moved(c)?;
    (time_clearly(c) != Some(moved)).then(|| {
        let fixed = s
            .findings
            .iter()
            .any(|f| matches!(f.state, State::Fixed | State::Less));
        let first = if fixed && moved == std::cmp::Ordering::Greater {
            "a finding fixed, but the time is up"
        } else {
            "only the time moved"
        };
        let band = if c.noise_ms.is_some() && c.noise_runs.unwrap_or(0) >= BAND_RUNS {
            format!("its runs vary by {}", sonde_fmt::duration(band_ms(c)))
        } else {
            format!(
                "{} run{} before can tell {} from noise",
                c.noise_runs.unwrap_or(1),
                if c.noise_runs.unwrap_or(1) == 1 {
                    ""
                } else {
                    "s"
                },
                sonde_fmt::duration(band_ms(c)),
            )
        };
        format!(
            "{first}, {} → {}: past what {band}, not by the {} a verdict needs; run it again",
            sonde_fmt::duration(c.wall_ms.0),
            with_again(c.wall_ms.1, c.again_ms),
            sonde_fmt::duration(clear_ms(c)),
        )
    })
}

/// A run's time, and its time run again: `812 ms (again 505 ms)`.
pub fn with_again(ms: f64, again: Option<f64>) -> String {
    let t = sonde_fmt::duration(ms);
    again.map_or(t.clone(), |a| {
        format!("{t} (again {})", sonde_fmt::duration(a))
    })
}

/// Says whether the run's wall time moved by no more than its band
/// ([`band_ms`]: the program's runs' noise, `noise` with the runs it is
/// read from, else the room of one run before): then what moved is not
/// told from noise, and no time is said saved.
pub fn within_noise(c: &mut RunChange, noise: Option<(f64, usize)>) {
    c.noise_ms = noise.map(|(band, _)| band);
    c.noise_runs = noise.map(|(_, n)| n);
    c.within_noise = time_gap(c).abs() <= band_ms(c);
}

/// A run against the program's run before it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SinceLast {
    /// The program, as its runs are grouped.
    pub program: String,
    /// The exit code the run failed with: it is not compared, and the
    /// program's kept findings are left as they were.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed: Option<i32>,
    /// The run recorded no request (nothing reached sonde): it is not
    /// compared, and the program's kept findings are left as they were.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub empty: bool,
    /// Every request the run recorded failed ([`all_failed`]): it did
    /// nothing, so it is not compared, and the program's kept findings and
    /// noise are left as they were (41.0).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub all_failed: bool,
    /// The run, or the run it is compared with (`show --since`), did not
    /// end whole ([`incomplete`]): no verdict is read, and the program's
    /// kept findings are left as they were (39.0).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub incomplete: bool,
    /// The run before, by path: none for a program's first run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous: Option<String>,
    /// The two runs compared: none for a program's first run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change: Option<RunChange>,
    /// The run's findings and those of the run before it no longer has,
    /// each where it stands.
    pub findings: Vec<FindingChange>,
    /// Why the program's kept findings were not read or written, when so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unsaved: Option<String>,
}

/// A run (`path`, its `header`, its `records` and `run`, them analysed)
/// against the program's run before it that did not fail, found in `dir`;
/// and the program's kept findings brought up to it when it is its newest
/// run. A run that failed, or recorded no request, is not compared. None for a run that is no
/// run of a program (a replay, an import, a trial, a trial's clean run of
/// another command: [`tried_otherwise`]). `named`: the run before it as
/// asked for (`sonde run --since`, which `verify` carries), not looked for.
pub fn since_last(
    dir: &Path,
    path: &Path,
    header: &RunHeader,
    records: &[Record],
    mut run: Run,
    prices: &dyn Fn(&str) -> RequestPrices,
    named: Option<&Path>,
) -> Option<SinceLast> {
    let key = crate::program::key_of(header)?;
    if !header.is_recording() {
        return None;
    }
    // nor is a run cut short: what it did not get to is not gone
    if header.incomplete {
        return Some(SinceLast {
            program: key,
            failed: None,
            empty: false,
            all_failed: false,
            incomplete: true,
            previous: None,
            change: None,
            findings: Vec::new(),
            unsaved: None,
        });
    }
    // a crash is no fix: what it did not get to is not gone
    if let Some(exit) = failed(path) {
        return Some(SinceLast {
            program: key,
            failed: Some(exit),
            empty: false,
            all_failed: false,
            incomplete: false,
            previous: None,
            change: None,
            findings: Vec::new(),
            unsaved: None,
        });
    }
    // nor is a run whose every request failed: it did nothing, and its
    // findings gone and its time are no fix (41.0)
    if !records.is_empty() && records.iter().all(crate::summary::is_failure) {
        return Some(SinceLast {
            program: key,
            failed: None,
            empty: false,
            all_failed: true,
            incomplete: false,
            previous: None,
            change: None,
            findings: Vec::new(),
            unsaved: None,
        });
    }
    // nor is a run nothing reached: what it did not see is not gone
    if records.is_empty() {
        return Some(SinceLast {
            program: key,
            failed: None,
            empty: true,
            all_failed: false,
            incomplete: false,
            previous: None,
            change: None,
            findings: Vec::new(),
            unsaved: None,
        });
    }
    let command = header.command.as_deref();
    let previous = match named {
        Some(p) => Some(p.to_path_buf()),
        None => previous_run(dir, &key, header, path),
    };
    // one asked for that failed or is not whole: compared with none, said
    // ([`unclear_why`])
    if let Some(p) = named.filter(|p| unfit(p).is_some()) {
        return Some(SinceLast {
            program: key,
            failed: None,
            empty: false,
            all_failed: false,
            incomplete: false,
            previous: Some(
                std::path::absolute(p)
                    .unwrap_or_else(|_| p.to_path_buf())
                    .to_string_lossy()
                    .into_owned(),
            ),
            change: None,
            findings: Vec::new(),
            unsaved: None,
        });
    }
    if let Some(p) = &previous
        && named.is_none()
        && tried_otherwise(
            path,
            false,
            command,
            crate::run::read_header(p)
                .and_then(|h| h.command)
                .as_deref(),
        )
    {
        return None;
    }
    // each finding by the name the program keeps it by, else by the run
    // before's: one told apart from a sibling that is gone since is the same
    let kept: Vec<String> = read(dir)
        .remove(&key)
        .map(|p| p.findings.into_keys().collect())
        .unwrap_or_default();
    let before = previous.as_ref().and_then(|p| {
        let s = crate::run::RunFile::open_lean(p).ok()?;
        let mut run = Run::analysed(
            &s.header,
            &s.records,
            &s.vitals,
            &prices(&s.header.endpoint),
        );
        run.take_kept_names(&kept);
        let other = crate::program::key_of(&s.header);
        Some((
            (s.header.command.clone(), s.header.whole_seconds, other),
            run,
        ))
    });
    if let Some((_, a)) = &before {
        run.take_names_after(a);
    }
    run.take_kept_names(&kept);
    let (change, mut findings) = match &before {
        Some(((command, whole_seconds, other), a)) => {
            run.measure(records, a);
            let mut c = crate::profile::compare_runs(a, &run)
                .of_programs(other.as_deref(), Some(&key))
                .of_commands(command.as_deref(), header.command.as_deref());
            c.waiting_known = !whole_seconds && !header.whole_seconds;
            let f = c.findings.clone();
            (Some(c), f)
        }
        None => (
            None,
            run.observations
                .iter()
                .filter(|o| !o.identity.is_empty())
                .map(|o| FindingChange {
                    identity: o.identity.clone(),
                    state: State::New,
                    level: o.level,
                    text: o.text.clone(),
                    phrases: o.phrases.clone(),
                    was: None,
                    counts: None,
                    predicted: Saving::predicted(o),
                    saved_requests: None,
                    saved: None,
                    saved_text: None,
                })
                .collect(),
        ),
    };
    // a run in the runs folder by its file name; one written elsewhere
    // with -o by its path: `a/r.sonde` and `b/r.sonde` are two runs (34.5.1
    // kept one, and no noise band was ever known of such a program)
    let canon = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let name = match path.file_name() {
        Some(n) if path.parent().is_some_and(|d| canon(d) == canon(dir)) => {
            n.to_string_lossy().into_owned()
        }
        Some(_) => canon(path).to_string_lossy().into_owned(),
        None => String::new(),
    };
    let created = header.created.to_rfc3339();
    // read, changed and kept under the index's lock: the app and the CLI
    // may record at once (nothing recorded here yet: a run written
    // elsewhere with -o)
    let recent = Recent {
        run: name.clone(),
        created: created.clone(),
        // (run again to confirm its time, by the nearest: a run a busy
        // machine slowed once says nothing of how its program varies, and
        // widened the band of the five after it)
        wall_ms: again_of(path).unwrap_or_else(|| run.program_ms.unwrap_or(run.profile.wall_ms)),
        findings: findings_of(command, &run.observations),
        cwd: header.cwd.clone(),
        pool: run.pool.clone().map(|t| crate::pool::Tried {
            ms: run.program_ms.unwrap_or(run.profile.wall_ms),
            requests: run.requests,
            ..t
        }),
    };
    let (unsaved, noise) = if dir.is_dir() {
        match crate::index::update(dir, |ix| {
            let mut kept = ix
                .folder
                .findings
                .get(&key)
                .and_then(|v| serde_json::from_value::<Program>(v.clone()).ok())
                .map(|mut p| {
                    p.rekey();
                    p
                })
                .unwrap_or_default();
            if let Some((_, a)) = before
                .as_ref()
                .filter(|(w, _)| w.2.as_deref() == Some(key.as_str()))
            {
                kept.mark_gone(&mut findings, a, &run);
            }
            // each fixed with the time its plan said it saves
            kept.predict(&mut findings);
            let changed = kept.take(&name, &created, &run.observations, &findings, Some(recent));
            // what the run's wall time moved by is said against the
            // program's own noise, read from its runs before this one
            let noise = noise_of(&kept, &created, &name, header.cwd.as_deref());
            let changes = match serde_json::to_value(&kept) {
                Ok(v) if changed => vec![(key.clone(), crate::index::Change::Findings(Some(v)))],
                _ => Vec::new(),
            };
            (changes, noise)
        }) {
            Ok(noise) => (None, noise),
            Err(e) => (Some(e.to_string()), None),
        }
    } else {
        (None, None)
    };
    let change = change.map(|mut c| {
        c.tolerance = crate::project::tolerance_of(header);
        as_confirmed(
            &mut c,
            previous.as_deref().and_then(again_of),
            again_of(path),
        );
        within_noise(&mut c, noise);
        if c.same_program {
            c.findings = findings.clone();
            c.calibration = crate::depth::calibrate(&c, &findings);
            c.appeared = said(&findings, &[State::New]);
            c.resolved = said(&findings, &[State::Fixed]);
        } else {
            findings.clear();
        }
        c
    });
    Some(SinceLast {
        program: key,
        failed: None,
        empty: false,
        all_failed: false,
        incomplete: false,
        // (always whole: `./r-2.sonde` read from another folder is another
        // run; one whole already as the runs list spells it, so the app
        // finds it there: Windows' `absolute` turns `C:/data\runs` round)
        previous: previous.map(|p| {
            if p.is_absolute() {
                p
            } else {
                std::path::absolute(&p).unwrap_or(p)
            }
            .to_string_lossy()
            .into_owned()
        }),
        change,
        findings,
        unsaved,
    })
}

/// Findings between two runs whose command changed
/// ([`crate::profile::RunChange::command_changed`]): what is fixed, less or
/// more is the workload's doing as much as a fix's, so none counts a saving,
/// and what is gone is not said fixed ([`State::Gone`]).
pub fn by_command(findings: &mut [FindingChange]) {
    for f in findings
        .iter_mut()
        .filter(|f| matches!(f.state, State::Fixed | State::Less | State::More))
    {
        f.saved_requests = None;
        f.saved = None;
        f.saved_text = None;
        if f.state == State::Fixed {
            f.state = State::Gone;
        }
    }
}

/// The findings in `states`, as they read.
pub fn said(findings: &[FindingChange], states: &[State]) -> Vec<FindingText> {
    findings
        .iter()
        .filter(|f| states.contains(&f.state))
        .map(|f| FindingText {
            text: f.text.clone(),
            phrases: f.phrases.clone(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::steady;

    #[test]
    fn a_step_is_two_speeds_and_no_noise() {
        // (newest first) one slow run after one fast: the fast one's side
        assert_eq!(steady(&[1400.0, 400.0]), [400.0]);
        assert_eq!(steady(&[1400.0, 400.0, 410.0]), [400.0, 410.0]);
        // slow twice: that is its speed now
        assert_eq!(steady(&[1400.0, 1410.0, 400.0, 405.0]), [1400.0, 1410.0]);
        // apart by what two runs may be
        assert_eq!(steady(&[1136.0, 739.0]).len(), 2);
    }
}
