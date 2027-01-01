//! The findings of a run ([`crate::episode::observations`]), each family of
//! them a detector of its own: a function of what a run's records and
//! operations are ([`Ctx`], built once) to the findings it makes.
//!
//! [`DETECTORS`] runs them in order, and the order is part of what they say:
//! findings that weigh the same keep the order they were found in, and one
//! detector leaves out what one before it claimed ([`Claims`]: the reads
//! `obs.rangeagain` counts are not `obs.nearranges`'). What several read
//! (the run's writes, the HEADs paired with a GET, the renames) is found
//! once, the first time one asks ([`Ctx::writes`], [`Ctx::headget`],
//! [`Ctx::renamed`]). A new analysis is a new detector, in its place in the
//! list.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::{Arc, OnceLock};

use chrono::{DateTime, Utc};
use reqlog::Record;

use crate::episode::{
    COALESCED, CRAWL, Episode, IDLE, MANY_CONNECTIONS, NEAR, NEAR_GROUP, NEAR_READS, Observation,
    Owners, RecordsById, SHARD, SMALL, SMALL_READ, Shape, THROTTLED_SHARE, WHOLE_READ,
    backoff_tries, common_folder, end_of, folder_of, header, human, is_write, later_page,
    opened_alone, query, response_header, sent_by_sdk, share_pct, sondes_fault,
};
use crate::phrase::{Phrase, p, plural};
use crate::summary::is_miss;
use sonde_proxy::part::{Format, part_of};

mod checksum;
mod connections;
mod consequence;
mod deletes;
mod failed;
mod headget;
mod hot;
mod kept;
mod listed;
mod lost;
mod missed;
mod moved;
mod outcome;
mod passed;
mod polled;
mod ranges;
mod rename;
mod rmw;
mod said;
pub(crate) mod serial;
pub(crate) mod slower;
mod small;
mod table;
mod throttled;
mod unfinished;
mod when;
mod wrong;

use headget::HeadGet;

/// A detector: adds the findings of one kind it makes of a run, leaving
/// out what one before it claimed. (Added to the run's, not returned: a
/// detector's findings at any threshold are many, and held once.)
pub(crate) type Detect = fn(&Ctx, &mut Claims, &mut Vec<Observation>);

/// Every detector, by the name of what it finds, in the order they run.
/// The order holds: findings that weigh the same stay in it, and
/// - `commits` and `relog` claim a table's requests, which `small`, `hot`,
///   `listed`, `rangeagain`, `crawl` and `serial` leave out;
/// - `hot` leaves out the HEADs `headget` pairs with a GET (found first,
///   by [`Ctx::headget`], whatever the place of `headget` here);
/// - `rangeagain` claims the reads it counts, which `nearranges` leaves out;
/// - `piecemeal` claims the writes `rmw` says nothing of but by two writers,
///   and `staleround` those it says nothing of;
/// - `deletes` leaves out the deletes of `rename` ([`Ctx::renamed`]).
pub(crate) const DETECTORS: &[(&str, Detect)] = &[
    ("commits", table::commits),
    ("relog", table::relog),
    ("failed", failed::failed),
    ("failedstore", failed::of_the_store),
    ("slower", slower::slower),
    ("unfinished", unfinished::unfinished),
    ("orphans", unfinished::orphans),
    ("small", small::puts),
    ("small.parts", small::parts),
    ("hot", hot::hot),
    ("listed", listed::listed),
    ("rangeagain", ranges::again),
    ("wholeread", ranges::whole),
    ("smallreads", small::reads),
    ("nearranges", ranges::near),
    ("crawl", listed::crawl),
    ("pages", listed::pages),
    ("headget", headget::headget),
    ("rename", rename::rename),
    ("markers", rename::markers),
    ("deletes", deletes::deletes),
    ("piecemeal", kept::piecemeal),
    ("staleround", consequence::stale_round),
    ("rmw", rmw::rmw),
    ("deletedfirst", wrong::deleted_first),
    ("earlymarker", wrong::early_marker),
    ("mixedread", wrong::mixed_read),
    ("siblings", wrong::siblings),
    ("firstpage", wrong::first_page),
    ("clockkeys", passed::clock_keys),
    ("nameorder", passed::name_order),
    ("raced", passed::raced),
    ("latekeys", kept::late_keys),
    ("passedover", passed::passed_over),
    ("movedfirst", passed::moved_first),
    ("neverread", outcome::never_read),
    ("nameinuse", consequence::name_in_use),
    ("ownoutput", consequence::own_output),
    ("misspelt", consequence::misspelt),
    ("deletedinuse", consequence::deleted_in_use),
    ("tagslost", consequence::tags_lost),
    ("renewed", consequence::renewed),
    ("notstored", consequence::not_stored),
    ("partlost", lost::part_lost),
    ("emptied", lost::emptied),
    ("sweptunread", lost::swept_unread),
    ("offsetlost", lost::offset_lost),
    ("abortedinuse", lost::aborted_in_use),
    ("classlost", lost::class_lost),
    ("metaignored", missed::meta_ignored),
    ("storedasked", missed::stored_asked),
    ("mirrored", missed::mirrored),
    ("stoppedatgap", missed::stopped_at_gap),
    ("elsewhere", missed::elsewhere),
    ("overlap", said::overlap),
    ("laterlook", said::later_look),
    ("deletednewer", said::deleted_newer),
    ("untyped", said::untyped),
    ("cachedlong", said::cached_long),
    ("tagged", said::tagged),
    ("leftover", kept::leftover),
    ("metalost", kept::meta_lost),
    ("coldsmall", kept::cold_small),
    ("polled", polled::polled),
    ("written", moved::written),
    ("unread", moved::unread),
    ("headlisted", listed::head_listed),
    ("unusednames", outcome::unused_names),
    ("readagain", outcome::read_again),
    ("growing", moved::growing),
    ("connections", connections::connections),
    ("checksum", checksum::checksum),
    ("throttled", throttled::throttled),
    ("prefixrate", throttled::prefixrate),
    ("serial", serial::serial),
];

/// The first of [`DETECTORS`], which claim a table's requests.
const TABLES: usize = 2;

/// The detectors that leave something but a table's requests to one after
/// them ([`Claims`]), and those they leave it to.
const CHAINS: &[&[&str]] = &[
    &["listed", "unusednames"],
    &["rangeagain", "nearranges"],
    &["piecemeal", "staleround", "rmw"],
];

/// What those hold that hold most, in bytes a request
/// ([`crate::at_once::within`]), beside the run's writes, which many ask for
/// and are found first. They go in this order, and the others last.
const HOLDS: &[(&str, usize)] = &[
    ("piecemeal", 24),
    ("small", 18),
    ("stoppedatgap", 18),
    ("leftover", 15),
    ("serial", 15),
    ("elsewhere", 14),
    ("hot", 8),
    ("neverread", 12),
    ("rangeagain", 10),
    ("passedover", 9),
    ("prefixrate", 9),
    ("storedasked", 9),
    ("smallreads", 2),
];

/// When the detectors `names`, one after another, have their turn, and what
/// they hold: a little, where none is of [`HOLDS`].
fn turn(names: &[&str]) -> (usize, usize) {
    (HOLDS.iter().enumerate())
        .find(|(_, (n, _))| names.contains(n))
        .map_or((HOLDS.len(), 2), |(at, (_, w))| (at, *w))
}

/// The detectors that say nothing where another finding says how it came to
/// be, or says it better: each with those.
const SAID_BY: &[(&str, &[&str])] = &[
    (
        "neverread",
        &[
            "obs.latekeys",
            "obs.passedover",
            "obs.nameorder",
            "obs.firstpage",
        ],
    ),
    (
        "readagain",
        &[
            "obs.rangeagain",
            "obs.hot",
            "obs.hot.many",
            "obs.hot.mixed",
            "obs.wholeread",
        ],
    ),
];

/// The most findings of one kind (a key read again and again, a prefix
/// listed again) made at any threshold ([`crate::episode::traces`]), those
/// that weigh the most: a trace is what a finding of the run before, at
/// most three of its kind, is told apart from when it is less, not fixed.
/// Every one of them was a finding each (35.0: 200 thousand prefixes each
/// listed twice held 200 thousand traces, a KiB each, more than the run).
pub(crate) const TRACES: usize = 1000;

/// What a detector leaves to another after it: the reads `obs.rangeagain`
/// counts (those it saves, and the first of each range it keeps), a
/// table's requests.
#[derive(Default)]
pub(crate) struct Claims {
    /// The requests of a table committed to a little at a time, or whose
    /// log is read again: what is wrong with them is that.
    /// (The same for every detector after `commits` and `relog`.)
    pub table: Arc<HashSet<u64>>,
    pub ranges: HashSet<u64>,
    /// The writes of objects rewritten a piece at a time: by one writer,
    /// what is wrong with them is that.
    pub pieces: HashSet<u64>,
    /// The writes of a round that came after its objects were read for the
    /// round before (`staleround`): what was read is not written back.
    pub stale: HashSet<u64>,
    /// The folders said to be listed again and again.
    pub listed: Vec<String>,
}

/// A run as its detectors read it: its records and operations, each record
/// by its id, which operation it is in, what it costs; and, found the first
/// time one asks, what several detectors read.
pub(crate) struct Ctx<'a> {
    pub records: &'a [Record],
    pub episodes: &'a [Episode],
    /// at any threshold ([`crate::episode::traces`])
    pub any: bool,
    /// of an imported log ([`when::of_a_log`]): looked at once, as a run that
    /// is none is gone through to its end
    pub log: bool,
    /// each record by its id: read once, for every finding that names requests
    pub by_id: RecordsById<'a>,
    /// which episode each record belongs to
    owner: Owners,
    pub total: usize,
    prices: crate::profile::RequestPrices,
    pub run_cost: f64,
    batches: &'a OnceLock<Vec<(usize, Vec<reqlog::Deleted>)>>,
    writes: OnceLock<Writes<'a>>,
    headget: OnceLock<HeadGet>,
    for_writes: OnceLock<HashSet<u64>>,
    renamed: OnceLock<(Vec<u64>, Vec<u64>)>,
    moved: OnceLock<Vec<(usize, crate::moved::Was)>>,
}

/// The run's writes by bucket ([`writes_by_bucket`]), and each bucket's by
/// key, then time (by place): where a key's are, and where those under a
/// prefix are (side by side, as keys sort). Asked whether a key, or a
/// prefix, was written between two times, they answer by a search, not by
/// going through the bucket's writes again for each question: a run's
/// reads and listings are each asked of, and a scan each was the time of
/// the run's reads times its writes (34.9: 29 s for 400 thousand requests,
/// a footer read again and a write in turn; 2 s in 35.0).
pub(crate) struct Writes<'a> {
    pub writes: HashMap<&'a str, Vec<(Order, &'a str)>>,
    pub by_key: HashMap<&'a str, Vec<u32>>,
}

impl<'a> Writes<'a> {
    /// The writes of key `k` of bucket `b`: the bucket's writes, and the
    /// places among them of the key's, in time order.
    pub(crate) fn of_key(&self, b: &str, k: &str) -> (&[(Order, &'a str)], &[u32]) {
        let (Some(w), Some(at)) = (self.writes.get(b), self.by_key.get(b)) else {
            return (&[], &[]);
        };
        let from = at.partition_point(|i| w[*i as usize].1 < k);
        let to = from + at[from..].partition_point(|i| w[*i as usize].1 == k);
        (w, &at[from..to])
    }

    /// Whether key `k` of bucket `b` was written strictly between `first`
    /// and `last`.
    pub(crate) fn key_written_between(&self, b: &str, k: &str, first: Order, last: Order) -> bool {
        let (w, at) = self.of_key(b, k);
        let next = at.partition_point(|i| w[*i as usize].0 <= first);
        at.get(next).is_some_and(|i| w[*i as usize].0 < last)
    }

    /// For each of `asked` (a bucket, a prefix, and two times), whether a
    /// key under the prefix was written strictly between the two times, in
    /// the order asked. All are answered at once: the bucket's writes in
    /// time order, each put in its place among the keys as its time comes
    /// (a tree of the latest written, by place), and each question answered
    /// when its later time comes, by the latest write before it under its
    /// prefix (those are side by side). Its time and memory are the
    /// bucket's writes and the questions, each by its logarithm.
    pub(crate) fn under_written_between(&self, asked: &[(&str, &str, Order, Order)]) -> Vec<bool> {
        let mut answers = vec![false; asked.len()];
        let mut by_bucket: HashMap<&str, Vec<usize>> = HashMap::new();
        for (i, (b, ..)) in asked.iter().enumerate() {
            by_bucket.entry(b).or_default().push(i);
        }
        for (b, mut questions) in by_bucket {
            let (Some(w), Some(at)) = (self.writes.get(b), self.by_key.get(b)) else {
                continue;
            };
            // where each write is among the keys
            let mut place = vec![0u32; w.len()];
            for (p, i) in at.iter().enumerate() {
                place[*i as usize] = p as u32;
            }
            let mut latest = Latest::new(w.len());
            questions.sort_unstable_by_key(|q| asked[*q].3);
            let mut next = 0;
            for q in questions {
                let (_, prefix, first, last) = asked[q];
                while next < w.len() && w[next].0 < last {
                    latest.set(place[next] as usize, w[next].0);
                    next += 1;
                }
                let from = at.partition_point(|i| w[*i as usize].1 < prefix);
                let to =
                    from + at[from..].partition_point(|i| w[*i as usize].1.starts_with(prefix));
                answers[q] = latest.most(from, to).is_some_and(|t| t > first);
            }
        }
        answers
    }
}

/// The latest of what is set at each place, over any stretch of places
/// (a tree of maxima, its leaves the places).
struct Latest {
    size: usize,
    tree: Vec<Option<Order>>,
}

impl Latest {
    fn new(size: usize) -> Latest {
        Latest {
            size,
            tree: vec![None; 2 * size],
        }
    }

    fn set(&mut self, place: usize, at: Order) {
        let mut i = place + self.size;
        self.tree[i] = self.tree[i].max(Some(at));
        while i > 1 {
            i /= 2;
            self.tree[i] = self.tree[2 * i].max(self.tree[2 * i + 1]);
        }
    }

    /// The latest set at the places `from..to`.
    fn most(&self, from: usize, to: usize) -> Option<Order> {
        let (mut l, mut r) = (from + self.size, to + self.size);
        let mut most = None;
        while l < r {
            if l % 2 == 1 {
                most = most.max(self.tree[l]);
                l += 1;
            }
            if r % 2 == 1 {
                r -= 1;
                most = most.max(self.tree[r]);
            }
            l /= 2;
            r /= 2;
        }
        most
    }
}

impl<'a> Ctx<'a> {
    /// The run's batch deletes are kept in `batches` (the run's writes name
    /// their keys), empty until a detector asks for the writes.
    pub(crate) fn new(
        records: &'a [Record],
        episodes: &'a [Episode],
        any: bool,
        batches: &'a OnceLock<Vec<(usize, Vec<reqlog::Deleted>)>>,
    ) -> Ctx<'a> {
        let by_id = RecordsById::of(records);
        let owner = Owners::of(episodes);
        let total = records.len().max(1);
        // what a finding that saves requests must save to be one: 1% of the
        // run's requests, or of its cost (at S3's prices: what is a share of
        // cost does not hang on the store)
        let prices = crate::profile::RequestPrices::default();
        let run_cost: f64 = records
            .iter()
            .map(|r| crate::profile::price(r, &prices))
            .sum();
        Ctx {
            records,
            episodes,
            any,
            log: when::of_a_log(records),
            by_id,
            owner,
            total,
            prices,
            run_cost,
            batches,
            writes: OnceLock::new(),
            headget: OnceLock::new(),
            for_writes: OnceLock::new(),
            renamed: OnceLock::new(),
            moved: OnceLock::new(),
        }
    }

    /// A threshold, or the least that is still the pattern.
    pub(crate) fn at(&self, normal: usize, least: usize) -> usize {
        if self.any { least } else { normal }
    }

    /// The most findings of one kind said: at any threshold, the
    /// [`TRACES`] that weigh the most.
    pub(crate) fn most(&self) -> usize {
        self.at(3, TRACES)
    }

    /// The episodes of these records, each once, in order.
    pub(crate) fn of_records(&self, ids: &mut dyn Iterator<Item = u64>) -> Vec<usize> {
        ids.filter_map(|id| self.owner.get(id).map(|i| i as usize))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }

    /// Whether a request is to a ready-made tool's own store.
    pub(crate) fn in_store(&self, id: u64) -> bool {
        let of = self
            .owner
            .get(id)
            .and_then(|i| self.episodes.get(i as usize));
        of.is_some_and(|e| e.format.is_some_and(|f| !f.is_table()))
    }

    pub(crate) fn of_episodes(&self, f: &dyn Fn(&Episode) -> bool) -> Vec<usize> {
        self.episodes
            .iter()
            .enumerate()
            .filter(|(_, e)| f(e))
            .map(|(i, _)| i)
            .collect()
    }

    pub(crate) fn cost_of(&self, ids: &[u64]) -> f64 {
        ids.iter()
            .filter_map(|id| self.by_id.get(id))
            .map(|r| crate::profile::price(r, &self.prices))
            .sum()
    }

    /// Whether what a finding saves is worth one: 1% of the run's requests
    /// or of its cost.
    pub(crate) fn worth(&self, saved: &[u64]) -> bool {
        saved.len() * 100 >= self.total
            || (self.run_cost > 0.0 && self.cost_of(saved) * 100.0 >= self.run_cost)
    }

    pub(crate) fn requests_of(&self, eps: &[usize]) -> usize {
        eps.iter()
            .map(|&i| self.episodes[i].requests())
            .sum::<usize>()
    }

    /// A record by its place in `records`: where it is (bucket, key).
    pub(crate) fn place(&self, i: &u32) -> (Option<&'a str>, Option<&'a str>) {
        let r = &self.records[*i as usize];
        (r.bucket.as_deref(), r.key.as_deref())
    }

    /// The run's batch deletes, each with the keys it names.
    pub(crate) fn batches(&self) -> &'a [(usize, Vec<reqlog::Deleted>)] {
        let cell: &'a OnceLock<_> = self.batches;
        cell.get_or_init(|| batch_deletes(self.records))
    }

    /// The run's writes: what tells a read that would answer the same again
    /// from one whose answer changed in between.
    pub(crate) fn writes(&self) -> &Writes<'a> {
        self.writes.get_or_init(|| {
            let writes = writes_by_bucket(self.records, self.batches());
            // each bucket's writes by key, then time (by place): where a key's are
            let by_key: HashMap<&str, Vec<u32>> = writes
                .iter()
                .map(|(b, w)| {
                    let mut at: Vec<u32> = (0..w.len() as u32).collect();
                    at.sort_unstable_by_key(|i| {
                        let (when, key) = w[*i as usize];
                        (key, when)
                    });
                    (*b, at)
                })
                .collect();
            Writes { writes, by_key }
        })
    }

    /// The writes of what an answer before had said ([`crate::moved`]).
    pub(crate) fn moved(&self) -> &[(usize, crate::moved::Was)] {
        self.moved
            .get_or_init(|| crate::moved::writes(self.records))
    }

    /// The reads that a write on a condition goes by ([`hot::for_writes`]).
    pub(crate) fn for_writes(&self) -> &HashSet<u64> {
        self.for_writes
            .get_or_init(|| hot::for_writes(self.records))
    }

    /// HEAD, then GET of the same object ([`headget::scan`]).
    pub(crate) fn headget(&self) -> &HeadGet {
        self.headget.get_or_init(|| headget::scan(self))
    }

    /// Copies out of `_temporary/` and the deletes of what they copied
    /// ([`rename::renamed_from_temporary`]).
    pub(crate) fn renamed(&self) -> &(Vec<u64>, Vec<u64>) {
        self.renamed
            .get_or_init(|| rename::renamed_from_temporary(self.records))
    }
}

pub(crate) fn said(level: &'static str, t: Phrase, episodes: Vec<usize>) -> Observation {
    Observation {
        level,
        text: t.en(),
        phrases: vec![t],
        episodes,
        impact: 0,
        saving: None,
        saving_text: None,
        saves_requests: 0,
        saves_ms: 0.0,
        saves_bytes: 0,
        saved_ids: Vec::new(),
        kept_ids: Vec::new(),
        keeps_bytes: false,
        timed_ids: Vec::new(),
        fixes: Vec::new(),
        mend: None,
        callers: Vec::new(),
        sdk: None,
        identity: String::new(),
        kind: String::new(),
        seen: None,
        needs: None,
        evidence: None,
        saves_cost: 0.0,
        expected: None,
        simulated: None,
        planned: None,
        near_threshold: false,
        hold_only: false,
    }
}

/// A finding that is likely a problem.
fn warn(t: Phrase, episodes: Vec<usize>) -> Observation {
    said("warn", t, episodes)
}

/// A finding to know of.
fn info(t: Phrase, episodes: Vec<usize>) -> Observation {
    said("info", t, episodes)
}

/// The findings of a run ([`crate::episode::observations`]), or at `any`
/// threshold ([`crate::episode::traces`]): each detector's in turn, then
/// sorted, named and told their fixes.
pub(crate) fn observations_at(
    records: &[Record],
    episodes: &[Episode],
    any: bool,
) -> Vec<Observation> {
    let batches = OnceLock::new();
    let ctx = Ctx::new(records, episodes, any, &batches);
    // a table's requests first, which nearly all leave out
    let mut claims = Claims::default();
    let mut found: Vec<Vec<Observation>> = DETECTORS.iter().map(|_| Vec::new()).collect();
    let (tables, rest) = DETECTORS.split_at(TABLES);
    let (of_tables, of_rest) = found.split_at_mut(TABLES);
    for ((_, detect), out) in tables.iter().zip(of_tables) {
        detect(&ctx, &mut claims, out);
    }
    // then every other, at once: those that leave something to another
    // ([`Claims`]) one after another among them
    let mut chains: Vec<Vec<(Detect, &mut Vec<Observation>)>> =
        CHAINS.iter().map(|_| Vec::new()).collect();
    let mut parts: Vec<((usize, usize), crate::at_once::Part)> = Vec::new();
    let (ctx_of, table) = (&ctx, &claims.table);
    for ((name, detect), out) in rest.iter().zip(of_rest) {
        if let Some(c) = CHAINS.iter().position(|c| c.contains(name)) {
            chains[c].push((*detect, out));
            continue;
        }
        let part = move || {
            let mut claims = Claims {
                table: table.clone(),
                ..Default::default()
            };
            detect(ctx_of, &mut claims, out);
        };
        parts.push((turn(&[name]), Box::new(part)));
    }
    for (names, chain) in CHAINS.iter().zip(chains) {
        let part = move || {
            let mut claims = Claims {
                table: table.clone(),
                ..Default::default()
            };
            for (detect, out) in chain {
                detect(ctx_of, &mut claims, out);
            }
        };
        parts.push((turn(names), Box::new(part)));
    }
    // (13 bytes a request, and kept: none of the detectors' own)
    let _ = ctx.writes();
    parts.sort_by_key(|((at, _), _)| *at);
    let parts = parts.into_iter().map(|((_, w), p)| (w, p)).collect();
    crate::at_once::within(records.len(), parts);
    let mut out = Vec::new();
    for ((name, _), mut found) in DETECTORS.iter().zip(found) {
        let by = SAID_BY.iter().find(|(n, _)| n == name).map(|(_, by)| by);
        let first = |o: &Observation| o.phrases.first().map_or("", |p| p.key);
        if !any && by.is_some_and(|by| out.iter().any(|o| by.contains(&first(o)))) {
            continue;
        }
        out.append(&mut found);
    }
    finish(&ctx, out)
}

/// The kinds of finding about requests made again and again: each names
/// first the caller of the program's own wrapper of the SDK's call, when
/// the wrapper is in another file (`job.py:4 load_conf`, not
/// `lib/store.py:4 get`), then the wrapper ([`sonde_proxy::callers::of_at`]).
pub(crate) const REPEATED: &[&str] = &[
    "obs.hot",
    "obs.serial",
    "obs.small",
    "obs.deletes",
    "obs.headget",
];

/// The findings of all detectors in order, the most telling first, each
/// with its fixes, callers and engine.
fn finish(ctx: &Ctx, mut out: Vec<Observation>) -> Vec<Observation> {
    let (records, episodes, any, by_id) = (ctx.records, ctx.episodes, ctx.any, &ctx.by_id);
    // the most telling first: warnings, then by the requests they bear on
    out.sort_by(|a, b| {
        (b.level == "warn")
            .cmp(&(a.level == "warn"))
            .then(b.impact.cmp(&a.impact))
    });
    // two of a run's findings that read the same once what changes between
    // runs is taken out (`t00/`, `t01/`) stay two, by their keys as they were
    crate::profile::name_findings(&mut out, &[]);
    // a trace is only told apart from a finding: no fix, no callers
    if any {
        return out;
    }
    let named = OnceLock::new();
    let tell = |o: &mut Observation| {
        // who in the program sent its requests
        let rs: Vec<&Record> = o
            .episodes
            .iter()
            .filter_map(|&i| episodes.get(i))
            .flat_map(|e| e.records.iter().filter_map(|id| by_id.get(id)))
            .collect();
        if let Some(first) = o.phrases.first() {
            // requests at once by those one after another, not all of their operations'
            let timed: Vec<&Record> = o.timed_ids.iter().filter_map(|id| by_id.get(id)).collect();
            let of = if timed.is_empty() { &rs } else { &timed };
            // what is read again and written by the program itself after
            // its first read: its copy is kept until the write, not for
            // the run (a copy kept past it answers what the write replaced)
            let aged = o.phrases.iter().any(|p| p.key == "obs.hot.aged");
            let rounds = o.phrases.iter().any(|p| p.key == "obs.serial.rounds");
            let rewritten = matches!(
                first.key,
                "obs.hot" | "obs.hot.mixed" | "obs.hot.many" | "obs.rangeagain"
            ) && written_after_first_read(
                o.kept_ids
                    .iter()
                    .chain(&o.saved_ids)
                    .filter_map(|id| by_id.get(id)),
                ctx.writes(),
            );
            o.fixes = crate::fixes::for_finding(first.key, of, rewritten, aged, rounds);
        }
        // of requests made again and again, where to change it first: the
        // caller of a wrapper in another file ([`REPEATED`]), then the wrapper
        let repeated = o
            .phrases
            .first()
            .is_some_and(|p| REPEATED.contains(&crate::profile::kind_of_phrase(p.key)));
        (o.callers, o.sdk) = sonde_proxy::callers::of_at(&rs, repeated);
        // aiobotocore's requests that no line of the program's awaited are a
        // package's (s3fs): code for a client the program does not have is none
        let awaited = |r: &Record| {
            header(r, sonde_proxy::callers::CALLER_HEADER).is_some()
                && !sonde_proxy::callers::looked(r)
        };
        let language = o.sdk.as_deref().and_then(crate::fixes::language);
        if language == Some(crate::fixes::ASYNCIO)
            && !rs.iter().any(|r| awaited(r))
            && *named.get_or_init(|| {
                records
                    .iter()
                    .any(|r| header(r, sonde_proxy::callers::CALLER_HEADER).is_some())
            })
        {
            o.fixes
                .retain(|f| !matches!(f.sdk, crate::fixes::ASYNCIO | "python"));
        }
        // the engine's own setting, where its requests are an engine's
        let formats: Vec<(Option<Format>, usize)> = o
            .episodes
            .iter()
            .filter_map(|&i| episodes.get(i))
            .map(|e| (e.format, e.records.len()))
            .collect();
        let engine = crate::engines::engine_of(&rs, &formats);
        crate::engines::apply(o, engine, &rs, records);
        // requests one after another are a warning only with the change that
        // sends them at once, in the language that sent them
        if o.level == "warn"
            && o.phrases.first().is_some_and(|p| p.key == "obs.serial")
            && crate::fixes::for_sdk(&o.fixes, o.sdk.as_deref()).is_none()
        {
            o.level = "info";
        }
    };
    let tell = &tell;
    let each = out.iter_mut();
    crate::at_once::all(
        records.len(),
        each.map(|o| Box::new(move || tell(o)) as crate::at_once::Part)
            .collect(),
    );
    // (a warning made no warning goes after those still one)
    out.sort_by_key(|o| o.level != "warn");
    out
}

/// The writes of a run by bucket, each with when it was sent and the key
/// it changed (a PUT, a copy onto it, a part, a completion, a delete, each
/// key a DeleteObjects names), in order: what tells a read that would answer
/// the same again from one whose answer changed in between.
fn writes_by_bucket<'a>(
    records: &'a [Record],
    batches: &'a [(usize, Vec<reqlog::Deleted>)],
) -> std::collections::HashMap<&'a str, Vec<(Order, &'a str)>> {
    // (each bucket's list made at its size: its writes counted first)
    let mut counts: std::collections::HashMap<&str, usize> = Default::default();
    for r in records.iter().filter(|r| !crate::profile::is_read(r)) {
        if let Some(b) = r.bucket.as_deref() {
            *counts.entry(b).or_default() += 1;
        }
    }
    let mut out: std::collections::HashMap<&str, Vec<(Order, &str)>> = counts
        .into_iter()
        .map(|(b, n)| (b, Vec::with_capacity(n)))
        .collect();
    for r in records.iter().filter(|r| !crate::profile::is_read(r)) {
        let Some(b) = r.bucket.as_deref() else {
            continue;
        };
        let at = order_of(r);
        let w = out.entry(b).or_default();
        if let Some(k) = r.key.as_deref() {
            w.push((at, k));
        }
    }
    for (i, keys) in batches {
        let r = &records[*i];
        if let Some(w) = r.bucket.as_deref().and_then(|b| out.get_mut(b)) {
            w.extend(keys.iter().map(|(k, _)| (order_of(r), k.as_str())));
        }
    }
    for w in out.values_mut() {
        w.sort_unstable();
    }
    out
}

/// The objects each DeleteObjects names, by the request's place in `records`.
pub(crate) fn batch_deletes(records: &[Record]) -> Vec<(usize, Vec<reqlog::Deleted>)> {
    records
        .iter()
        .enumerate()
        .filter(|(_, r)| r.kind == "DeleteObjects")
        .filter_map(|(i, r)| {
            let keys = reqlog::deleted_objects(r.rare().request_body.as_deref()?);
            (!keys.is_empty()).then_some((i, keys))
        })
        .collect()
}

/// When a request was sent, as requests are ordered: its time in
/// nanoseconds, then its id.
type Order = (i64, u64);

fn order_of(r: &Record) -> Order {
    (r.time.timestamp_nanos_opt().unwrap_or(i64::MAX), r.id)
}

/// Whether the program wrote any object of `reads` (a finding's: those a
/// copy kept would answer, and each stretch's first) after its first read
/// of it: a PUT, a copy onto it, a completed upload, a delete, a batch
/// delete that names it ([`Writes`]). Such a key's reads
/// are counted stretch by stretch ([`unchanging`]), and a copy of it is one
/// to drop on each write, never one kept for the run.
fn written_after_first_read<'a>(reads: impl Iterator<Item = &'a Record>, writes: &Writes) -> bool {
    let mut first: std::collections::HashMap<(&str, &str), Order> = Default::default();
    for r in reads {
        let (Some(b), Some(k)) = (r.bucket.as_deref(), r.key.as_deref()) else {
            continue;
        };
        let at = order_of(r);
        first
            .entry((b, k))
            .and_modify(|f| *f = at.min(*f))
            .or_insert(at);
    }
    first.into_iter().any(|((b, k), read)| {
        // the key's writes, in time order: the last is the one to look at
        let (w, at) = writes.of_key(b, k);
        at.last().is_some_and(|i| w[*i as usize].0 > read)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(id: u64, at_ms: i64, method: &str, op: &str, key: &str) -> Record {
        Record {
            id,
            time: DateTime::from_timestamp_millis(1_700_000_000_000 + at_ms).unwrap(),
            method: method.into(),
            kind: op.into(),
            bucket: Some("b".into()),
            key: Some(key.into()),
            status: Some(200),
            latency_ms: 5.0,
            response_bytes: Some(10).into(),
            ..Default::default()
        }
    }

    /// Runs one detector alone, by its name in [`DETECTORS`].
    fn alone(name: &str, records: &[Record], any: bool) -> Vec<Observation> {
        let episodes = crate::episode::episodes(records);
        let batches = OnceLock::new();
        let ctx = Ctx::new(records, &episodes, any, &batches);
        let (_, detect) = DETECTORS.iter().find(|(n, _)| *n == name).unwrap();
        let mut out = Vec::new();
        detect(&ctx, &mut Claims::default(), &mut out);
        out
    }

    /// What [`Writes`] answers by a search, as a scan of the bucket's
    /// writes answered it before 35.0: whether a write that `changes`
    /// sits strictly between `first` and `last`.
    fn scanned(
        writes: &[(Order, &str)],
        first: Order,
        last: Order,
        changes: impl Fn(&str) -> bool,
    ) -> bool {
        let from = writes.partition_point(|(at, _)| *at <= first);
        writes[from..]
            .iter()
            .take_while(|(at, _)| *at < last)
            .any(|(_, k)| changes(k))
    }

    #[test]
    fn a_key_or_a_prefix_written_between_is_found_as_a_scan_found_it() {
        // a few buckets' writes of keys under a few prefixes, some at the
        // same time (a batch delete's), and every question asked of them
        let keys = ["a", "a/", "a/1", "a/2", "ab", "b/x", "b/x/y", "c", ""];
        let records: Vec<Record> = (0..400u64)
            .map(|i| {
                let k = keys[(i * 7 % keys.len() as u64) as usize];
                let (method, op) = if i % 3 == 0 {
                    ("GET", "GetObject")
                } else {
                    ("PUT", "PutObject")
                };
                let mut r = rec(i + 1, (i as i64 * 37) % 500, method, op, k);
                r.bucket = Some(["b", "c"][(i % 2) as usize].into());
                r
            })
            .collect();
        let batches = OnceLock::new();
        let episodes = crate::episode::episodes(&records);
        let ctx = Ctx::new(&records, &episodes, false, &batches);
        let writes = ctx.writes();
        let times: Vec<Order> = records.iter().map(order_of).collect();
        let mut asked = Vec::new();
        for b in ["b", "c", "none"] {
            for k in keys.iter().chain(&["a/1/", "z"]) {
                for (i, first) in times.iter().enumerate().step_by(13) {
                    for last in times.iter().skip(i % 5).step_by(17) {
                        let w = writes.writes.get(b).map_or(&[][..], Vec::as_slice);
                        assert_eq!(
                            writes.key_written_between(b, k, *first, *last),
                            scanned(w, *first, *last, |x| x == *k),
                            "{b}/{k} {first:?} {last:?}"
                        );
                        asked.push((b, *k, *first, *last));
                    }
                }
            }
        }
        let answered = writes.under_written_between(&asked);
        for ((b, prefix, first, last), answer) in asked.iter().zip(answered) {
            let w = writes.writes.get(b).map_or(&[][..], Vec::as_slice);
            assert_eq!(
                answer,
                scanned(w, *first, *last, |k| k.starts_with(prefix)),
                "{b}/{prefix} {first:?} {last:?}"
            );
        }
    }

    /// The lists that say which detectors go at once name detectors, and none
    /// leaves something to one that no chain puts after it (53.0: one read
    /// what those before it had found, and said it again).
    #[test]
    fn detectors_at_once_leave_nothing_to_each_other_but_in_a_chain() {
        let at = |n: &str| DETECTORS.iter().position(|(m, _)| *m == n);
        for n in (CHAINS.iter().flat_map(|c| c.iter()))
            .chain(HOLDS.iter().map(|(n, _)| n))
            .chain(SAID_BY.iter().map(|(n, _)| n))
        {
            assert!(at(n).is_some_and(|i| i >= TABLES), "{n}");
        }
        for c in CHAINS {
            assert!(c.is_sorted_by_key(|n| at(n)), "{c:?}");
        }
        // what a detector finds it says without looking at what was found
        for f in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/src/detect")).unwrap() {
            let path = f.unwrap().path();
            let text = std::fs::read_to_string(&path).unwrap();
            if !path.ends_with("mod.rs") {
                assert!(!text.contains("(out.iter())"), "{}", path.display());
                assert!(!text.contains("out.iter().any("), "{}", path.display());
            }
        }
    }

    #[test]
    fn each_detector_is_named_once() {
        let names: HashSet<&str> = DETECTORS.iter().map(|(n, _)| *n).collect();
        assert_eq!(names.len(), DETECTORS.len());
        let at = |n: &str| DETECTORS.iter().position(|(m, _)| *m == n).unwrap();
        // what one claims, the other after it leaves out
        assert!(at("rangeagain") < at("nearranges"));
        assert!(at("rename") < at("deletes"));
    }

    #[test]
    fn a_detector_is_run_alone() {
        // a HEAD, then a GET of the same object, three times
        let records: Vec<Record> = (0..3)
            .flat_map(|i| {
                let key = format!("in/{i}");
                [
                    rec(2 * i + 1, 1000 * i as i64, "HEAD", "HeadObject", &key),
                    rec(2 * i + 2, 1000 * i as i64 + 10, "GET", "GetObject", &key),
                ]
            })
            .collect();
        let found = alone("headget", &records, false);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].phrases[0].key, "obs.headget");
        assert_eq!(found[0].saved_ids, vec![1, 3, 5]);
        // no other detector finds it: the run's whole findings are its alone
        let all = observations_at(&records, &crate::episode::episodes(&records), false);
        assert_eq!(all.len(), 1);
        assert!(alone("hot", &records, false).is_empty());
    }

    #[test]
    fn a_range_read_again_is_not_counted_as_near_ones_too() {
        // the same ten ranges of one object read again: `obs.rangeagain`'s,
        // and `obs.nearranges` finds them alone, but not after it
        let records: Vec<Record> = (0..20u64)
            .map(|i| {
                let mut r = rec(i + 1, i as i64 * 10, "GET", "GetObject", "t/f.parquet");
                let at = (i % 10) * 100;
                r.lists_mut().request_headers = vec![reqlog::Header {
                    name: "Range".into(),
                    value: format!("bytes={}-{}", at, at + 99).into(),
                }];
                r
            })
            .collect();
        let episodes = crate::episode::episodes(&records);
        let batches = OnceLock::new();
        let ctx = Ctx::new(&records, &episodes, true, &batches);
        let near = |claims: &mut Claims| {
            let mut out = Vec::new();
            ranges::near(&ctx, claims, &mut out);
            out
        };
        assert!(!near(&mut Claims::default()).is_empty());
        let mut claims = Claims::default();
        let mut again = Vec::new();
        ranges::again(&ctx, &mut claims, &mut again);
        assert!(!again.is_empty());
        assert!(!claims.ranges.is_empty());
        let after = near(&mut claims);
        assert!(after.is_empty(), "{after:?}");
    }
}
