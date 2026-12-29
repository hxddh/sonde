//! The claims of an earlier run's review held to a later run, of the program
//! after its change: each is gone, still there, or not known. Three things
//! can tell, in this order of weight: a trial of the later run, its
//! recording, and an agent whose facts about the later run hold. What still
//! stands stands whatever else is said; nothing is said gone for want of
//! looking (a kind of request the later run never made tells nothing).

use super::*;

/// What became of a claim.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Now {
    Gone,
    Still,
    Unknown,
}

impl Now {
    pub fn label(self) -> &'static str {
        match self {
            Now::Gone => "gone",
            Now::Still => "still",
            Now::Unknown => "unknown",
        }
    }
}

/// What told.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum By {
    Trial,
    Recording,
    Agent,
}

/// An earlier run's claims, each with what became of it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Since {
    /// The earlier run's file name.
    pub run: String,
    pub gone: usize,
    pub still: usize,
    pub unknown: usize,
    /// Both runs whole, as measured. None: a review of before 51.1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub measured: Option<Measured>,
    pub claims: Vec<Followed>,
}

/// The earlier run and the later one, in figures: whatever changed between.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Measured {
    pub before: Figures,
    pub now: Figures,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Figures {
    pub requests: u64,
    /// Sent and received.
    pub bytes: u64,
    /// As the run's summary says its time.
    pub ms: f64,
}

impl Figures {
    fn of(run: &RunFile) -> Figures {
        let s = crate::summary::summarize_run(&run.records, &run.header);
        Figures {
            requests: s.requests,
            bytes: s.bytes_up + s.bytes_down,
            ms: (s.wall_ms() * 10.0).round() / 10.0,
        }
    }
}

impl Measured {
    pub fn line(&self) -> String {
        let (a, b) = (self.before, self.now);
        format!(
            "the whole run, then and now: {} → {} requests, {} → {}, {} → {}",
            sonde_fmt::count(a.requests),
            sonde_fmt::count(b.requests),
            sonde_fmt::bytes(a.bytes),
            sonde_fmt::bytes(b.bytes),
            sonde_fmt::duration(a.ms),
            sonde_fmt::duration(b.ms),
        )
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Followed {
    pub now: Now,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<By>,
    /// The claim as it stood in the earlier run.
    pub title: String,
    pub standing: Standing,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub because: Vec<Said>,
    /// The agent's words of it now.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub why: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub facts: Vec<Checked>,
    /// The later run's requests it is told by, and the lines that sent them.
    pub requests: Vec<u64>,
    pub places: Vec<String>,
    /// Before and now, as pictures of requests.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<crate::evidence::Evidence>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<crate::evidence::Evidence>,
}

/// What an agent says became of a claim: its number in the case's list.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Word {
    pub claim: usize,
    pub now: String,
    pub why: String,
    pub facts: Vec<Fact>,
}

/// The claims followed: those that stood.
fn stood(before: &Review) -> impl Iterator<Item = &Judged> {
    (before.claims.iter()).filter(|c| c.standing != Standing::Unproven)
}

/// The part of the case that asks about them. None: none stood.
pub fn ask(before: &Review) -> Option<String> {
    let mut out = String::new();
    for (i, c) in stood(before).enumerate() {
        let _ = write!(out, "{}. {}\n   why: {}\n", i + 1, c.title, c.why);
        if !c.change.is_empty() {
            let _ = writeln!(out, "   change asked for: {}", c.change);
        }
        if !c.places.is_empty() {
            let _ = writeln!(out, "   it was at: {}", c.places.join(", "));
        }
    }
    if out.is_empty() {
        return None;
    }
    Some(format!(
        r#"
## What was said of an earlier run

The program may have been changed since. Of each of these, say whether this run, and the code as it now is, still have it.
{out}
Put your answers beside "claims", each with facts of this run (its numbers, its code) that sonde can check; a fact about a
request, or the code that now does otherwise. "now" is "gone", "still" or "unknown" (the run or the code does not tell):
{{"claims":[...],"before":[{{"claim":1,"now":"gone","why":"...","facts":[{{"is":"code","place":"load.py:40","text":"IfMatch=etag"}}]}}]}}
In "claims" give only what is new: none of these again.
"#
    ))
}

/// The facts that are themselves of data gone wrong, or could be.
const TELLS: &[&str] = &["lost-write", "gone-unread", "stale", "unlisted"];

/// The facts of one kind tried in the later run, at the most.
const TRIED: usize = 400;

/// Whether what `old` said of the earlier run is so of the later: of any
/// requests of its shape. None: the later run has none such, or too many.
fn again_so(
    old: &Fact,
    earlier: &HashMap<u64, &Record>,
    told: &Told,
    shapes: &HashMap<(String, String), Vec<usize>>,
) -> Option<(bool, Vec<u64>)> {
    let shape = |id: Option<u64>| shapes.get(&shape_of(earlier.get(&id?)?));
    let rec = |i: &usize| &told.records[*i];
    let ends = shape(old.write.or(old.delete).or(old.then).or(old.list))?;
    let firsts = shape(old.lost.or(old.write))?;
    let reads = old.read.map(|r| shape(Some(r)));
    if let Some(None) = reads {
        return None;
    }
    let mut tried = 0;
    let mut looked = false;
    for e in ends.iter().map(rec) {
        // the last write before it is the one it can have undone
        let before = |r: &&Record| r.id != e.id && end_us(r) <= start_us(e);
        let of_one = |r: &&Record| {
            old.is == "stale" || old.is == "unlisted" || Told::same(r, e).is_ok() || {
                Told::object(r).is_some_and(|o| told.deletes(e, o))
            }
        };
        for l in (firsts.iter().rev().map(rec))
            .filter(before)
            .filter(of_one)
            .take(8)
        {
            let read = match &reads {
                None => None,
                Some(all) => {
                    let of = |r: &&Record| {
                        Told::same(r, l).is_ok() && start_us(r) <= start_us(l) && r.id != l.id
                    };
                    match (all.iter().copied().flatten().rev().map(rec)).find(of) {
                        Some(r) => Some(r.id),
                        None => continue,
                    }
                }
            };
            let mut f = Fact {
                is: old.is.clone(),
                read,
                ..Fact::default()
            };
            match old.is.as_str() {
                "unlisted" => (f.list, f.write) = (Some(e.id), Some(l.id)),
                "stale" => (f.lost, f.then) = (Some(l.id), Some(e.id)),
                _ if old.delete.is_some() => (f.lost, f.delete) = (Some(l.id), Some(e.id)),
                _ => (f.lost, f.write) = (Some(l.id), Some(e.id)),
            }
            looked = true;
            tried += 1;
            match told.fact(&f) {
                Ok(_) => return Some((true, f.ids().collect())),
                Err(no) if no.key == "review.no.names" => return None,
                Err(_) => {}
            }
            if tried >= TRIED {
                return None;
            }
        }
    }
    // (the write it undid is not made now, though the one that undid it is)
    (looked || !ends.is_empty()).then_some((false, Vec::new()))
}

/// A request's kind and its key's shape: what stays from run to run.
fn shape_of(r: &Record) -> (String, String) {
    let on = r.key.as_deref().or(query(r, "prefix")).unwrap_or("");
    (r.kind.as_str().to_string(), bare(&stable(on)))
}

/// The claims of `before`, the review of the run `earlier`, held to `run`.
/// `was`: that run, where it can be read; `words`: what an agent said of them.
pub fn follow(
    name: &str,
    before: &Review,
    was: Option<&RunFile>,
    run: &RunFile,
    dir: Option<&Path>,
    trials: &[Trial],
    words: &[Word],
) -> Since {
    let measured = was.map(|was| Measured {
        before: Figures::of(was),
        now: Figures::of(run),
    });
    let earlier = was.map_or(&[][..], |was| &was.records);
    let told = Told::new(run, dir);
    let start = run.records.iter().map(start_us).min().unwrap_or(0);
    let batches: Vec<_> = told.gone.iter().map(|(i, k)| (*i, k.clone())).collect();
    let earlier: HashMap<u64, &Record> = earlier.iter().map(|r| (r.id, r)).collect();
    let mut shapes: HashMap<(String, String), Vec<usize>> = HashMap::new();
    for (i, r) in run.records.iter().enumerate() {
        shapes.entry(shape_of(r)).or_default().push(i);
    }
    let claims: Vec<Followed> = stood(before)
        .enumerate()
        .map(|(i, c)| {
            let word = words.iter().find(|w| w.claim == i + 1);
            let mut f = one(c, word, &told, trials, &earlier, &shapes);
            if f.requests.is_empty() {
                // what the earlier ones were, as this run made them
                f.requests = alike(c, &earlier, &run.records, &shapes);
            }
            let own: std::collections::HashSet<u64> = f.requests.iter().copied().collect();
            f.places = places(
                (f.requests.iter())
                    .filter_map(|id| told.by_id.get(id))
                    .map(|i| &run.records[*i]),
            );
            f.after = crate::evidence::of(&run.records, &batches, &own, start);
            f
        })
        .collect();
    let n = |w: Now| claims.iter().filter(|c| c.now == w).count();
    Since {
        run: name.to_string(),
        gone: n(Now::Gone),
        still: n(Now::Still),
        unknown: n(Now::Unknown),
        measured,
        claims,
    }
}

/// The later run's requests of the shapes the claim was about: a few of
/// each, the first and those of the objects the others are of.
fn alike(
    c: &Judged,
    earlier: &HashMap<u64, &Record>,
    records: &[Record],
    shapes: &HashMap<(String, String), Vec<usize>>,
) -> Vec<u64> {
    let mut out = BTreeSet::new();
    let mut seen: BTreeMap<(String, String), usize> = BTreeMap::new();
    for r in c.requests.iter().take(24).filter_map(|id| earlier.get(id)) {
        let shape = shape_of(r);
        let at = seen.entry(shape.clone()).or_default();
        if let Some(i) = shapes.get(&shape).and_then(|all| all.get(*at)) {
            out.insert(records[*i].id);
            *at += 1;
        }
    }
    out.into_iter().collect()
}

fn one(
    c: &Judged,
    word: Option<&Word>,
    told: &Told,
    trials: &[Trial],
    earlier: &HashMap<u64, &Record>,
    shapes: &HashMap<(String, String), Vec<usize>>,
) -> Followed {
    let mut out = Followed {
        now: Now::Unknown,
        by: None,
        title: c.title.clone(),
        standing: c.standing,
        because: Vec::new(),
        why: word.map(|w| plain(&w.why)).unwrap_or_default(),
        facts: Vec::new(),
        requests: Vec::new(),
        places: Vec::new(),
        before: c.evidence.clone(),
        after: None,
    };
    let mut said_so: Vec<(Now, By, Option<Said>, Vec<u64>)> = Vec::new();
    // a trial of it, on the later run
    if let Some(name) = c.named.as_deref()
        && let Some(t) = trials.iter().rev().find(|t| t.scenario == name)
    {
        let args = [("trial", name.to_string())];
        match t.standing {
            Verdict::Broke | Verdict::Degraded => {
                let why = said("review.after.broke", &args);
                said_so.push((Now::Still, By::Trial, Some(why), Vec::new()));
            }
            Verdict::Survived | Verdict::Leftovers => {
                let why = said("review.after.survived", &args);
                said_so.push((Now::Gone, By::Trial, Some(why), Vec::new()));
            }
            _ => {}
        }
    }
    // what it rested on, looked for in the later run
    let mut gone = Vec::new();
    let mut rests = 0;
    for f in (c.facts.iter())
        .filter(|f| f.holds && TELLS.contains(&f.is.as_str()))
        .filter_map(|f| f.given.as_ref())
    {
        rests += 1;
        match again_so(f, earlier, told, shapes) {
            // (a write lost is a mistake wherever it is; the others are one
            // where the program means otherwise, which it alone knows)
            Some((true, ids)) if f.is == "lost-write" => {
                let why = said("review.after.lost", &[]);
                said_so.push((Now::Still, By::Recording, Some(why), ids));
            }
            Some((true, _)) => out
                .because
                .push(said("review.after.so", &[("is", f.is.clone())])),
            Some((false, _)) => gone.push(f),
            None => out
                .because
                .push(said("review.after.none", &[("is", f.is.clone())])),
        }
    }
    if rests > 0 && gone.len() == rests {
        let why = said(
            "review.after.not",
            &[("n", rests.to_string()), ("s", plural(rests))],
        );
        said_so.push((Now::Gone, By::Recording, Some(why), Vec::new()));
    }
    // the agent's word, where its facts of the later run hold
    if let Some(w) = word {
        let mut ids = Vec::new();
        for f in w.facts.iter().take(12) {
            ids.extend(f.ids().filter(|id| told.by_id.contains_key(id)));
            out.facts.push(checked(told, f));
        }
        let holds =
            out.facts.iter().any(|f| f.holds) && !out.facts.iter().any(|f| !f.holds && !f.untold);
        let now = match w.now.trim().to_ascii_lowercase().as_str() {
            "gone" => Some(Now::Gone),
            "still" => Some(Now::Still),
            _ => None,
        };
        match now {
            Some(now) if holds => said_so.push((now, By::Agent, None, ids)),
            Some(_) => out.because.push(said("review.after.word", &[])),
            None => {}
        }
    }
    let still = said_so.iter().position(|s| s.0 == Now::Still);
    let told_by = still.or_else(|| (!said_so.is_empty()).then_some(0));
    if let Some(i) = told_by {
        let (now, by, why, ids) = said_so.swap_remove(i);
        out.now = now;
        out.by = Some(by);
        out.because = why.into_iter().collect();
        out.requests = ids
            .into_iter()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
    } else if out.because.is_empty() {
        out.because.push(said("review.after.untold", &[]));
    }
    out
}
