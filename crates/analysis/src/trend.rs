//! A program over its runs: what one commit, one read of a table, one
//! listing takes, run by run, with its own time and what it reads again.
//! A run's totals move with how much work it was given; what one operation
//! takes moves when the program, or its data, does. Of each: since which
//! run it is worse, or that it takes more every run.

use serde::{Deserialize, Serialize};

use crate::phrase::{Phrase, p, plural};
use crate::program::RunPoint;
use crate::why::Kind;

/// Operations of one kind on one table or folder, in one of a program's runs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OperationPoint {
    pub kind: String,
    pub on: String,
    pub count: usize,
    pub requests: usize,
    /// What one of them takes, the median.
    pub median_requests: usize,
}

/// The kinds of operation a run's figures keep, and the runs before a
/// change that it is held against.
const KEPT: usize = 6;
const BEFORE: usize = 5;

/// What a run's figures keep of its operations: the ones that sent most.
pub fn operations(kinds: &[Kind]) -> Vec<OperationPoint> {
    kinds
        .iter()
        .take(KEPT)
        .map(|k| OperationPoint {
            kind: k.kind.clone(),
            on: k.on.clone(),
            count: k.count,
            requests: k.requests,
            median_requests: k.median_requests,
        })
        .collect()
}

/// What a run's figures keep of what its time went to.
pub fn states(whole: Option<&crate::whole::Whole>) -> Vec<crate::program::StatePoint> {
    let parts = whole.into_iter().flat_map(|w| &w.parts);
    parts
        .map(|p| crate::program::StatePoint {
            state: p.state.name().into(),
            ms: p.ms,
        })
        .collect()
}

/// One figure of a program over its runs.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Trend {
    /// `operation` (the requests of one), `count` (how many a run made, of
    /// calls that are one request each: more work, or more than it takes), `own` (ms the program computed or
    /// waited with no request in flight), `again` (the share of requests
    /// that read what the run had read before, in %) or `total` (ms, the
    /// program from its start to its exit).
    pub figure: &'static str,
    /// Of `operation` and `count`: which.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on: Option<String>,
    /// One for each run, oldest first; none where the run has none.
    pub values: Vec<Option<f64>>,
    /// Since which run it is worse.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worse: Option<Worse>,
    pub phrases: Vec<Phrase>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Worse {
    /// The first run it was worse in, by its place in the runs.
    pub run: usize,
    /// The last value before, and the newest run's.
    pub from: f64,
    pub to: f64,
    /// It takes more every run, rather than from one run on.
    pub steadily: bool,
}

/// By how much at least a figure is worse: a share, and an amount.
fn least(figure: &str) -> (f64, f64) {
    match figure {
        // (a program's own time moves with the machine it ran on)
        "own" | "total" => (1.5, 100.0),
        "again" => (1.2, 10.0),
        _ => (1.2, 2.0),
    }
}

/// Since when a figure is worse: the run from which every one is above all
/// of the [`BEFORE`] before it, the largest such step; else a rise a little
/// every run. None when the newest run is no worse.
fn worse(figure: &str, values: &[Option<f64>]) -> Option<Worse> {
    let known: Vec<(usize, f64)> = values
        .iter()
        .enumerate()
        .filter_map(|(i, v)| Some((i, (*v)?)))
        .collect();
    let (share, amount) = least(figure);
    let past = |lo: f64, hi: f64| hi >= lo * share && hi - lo >= amount;
    let (newest, to) = *known.last()?;
    if newest + 1 != values.len() {
        return None;
    }
    let mut found: Option<(f64, usize)> = None;
    for i in 1..known.len() {
        let since = known[i..].iter().map(|x| x.1).fold(f64::MAX, f64::min);
        let before = known[i.saturating_sub(BEFORE)..i]
            .iter()
            .map(|x| x.1)
            .fold(0.0, f64::max);
        if past(before, since) && found.is_none_or(|(step, _)| since - before > step) {
            found = Some((since - before, i));
        }
    }
    if let Some((_, i)) = found {
        return Some(Worse {
            run: known[i].0,
            from: known[i - 1].1,
            to,
            steadily: false,
        });
    }
    // (a step a run too small to be one: read as an operation's own growth is)
    let whole: Vec<usize> = known.iter().map(|x| x.1.round() as usize).collect();
    let from = known[0].1;
    (!matches!(figure, "own" | "total") && past(from, to) && crate::why::growth(&whole).is_some())
        .then_some(Worse {
            run: known[0].0,
            from,
            to,
            steadily: true,
        })
}

/// The figures of a program's runs (oldest first) that say how it does its
/// work, of what its newest run did: what one operation of each kind takes,
/// its own time, what it reads again. Worse ones first.
pub fn trends(runs: &[RunPoint]) -> Vec<Trend> {
    let Some(newest) = runs.last().filter(|_| runs.len() > 1) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut add = |figure: &'static str, of: Option<&OperationPoint>, values: Vec<Option<f64>>| {
        if values.iter().flatten().count() < 2 {
            return;
        }
        let worse = worse(figure, &values);
        let phrases = said(figure, of, &values, worse.as_ref());
        out.push(Trend {
            figure,
            kind: of.map(|o| o.kind.clone()),
            on: of.map(|o| o.on.clone()),
            text: crate::phrase::en(&phrases),
            phrases,
            values,
            worse,
        });
    };
    for o in &newest.operations {
        let of = |f: fn(&OperationPoint) -> usize| -> Vec<Option<f64>> {
            runs.iter()
                .map(|r| {
                    let same = |x: &&OperationPoint| x.kind == o.kind && x.on == o.on;
                    r.operations.iter().find(same).map(|x| f(x) as f64)
                })
                .collect()
        };
        let each = of(|x| x.median_requests);
        if each.iter().flatten().any(|v| *v > 1.0) {
            add("operation", Some(o), each);
        } else {
            add("count", Some(o), of(|x| x.count));
        }
    }
    add("total", None, runs.iter().map(|r| r.program_ms).collect());
    add("own", None, runs.iter().map(|r| r.own_ms).collect());
    if runs.iter().any(|r| r.again_requests > 0) {
        let share = |r: &RunPoint| {
            // (a run kept before 44.0 has no operations, nor this)
            (!r.operations.is_empty())
                .then(|| (r.again_requests as f64 * 100.0 / r.requests.max(1) as f64).round())
        };
        add("again", None, runs.iter().map(share).collect());
    }
    out.sort_by_key(|t| t.worse.is_none());
    out
}

fn value(figure: &str, v: f64) -> String {
    match figure {
        "own" | "total" => sonde_fmt::duration(v),
        "again" => format!("{v:.0}%"),
        _ => sonde_fmt::count(v as u64),
    }
}

fn said(
    figure: &str,
    of: Option<&OperationPoint>,
    values: &[Option<f64>],
    worse: Option<&Worse>,
) -> Vec<Phrase> {
    let mut out = match of {
        Some(o) if figure == "count" => vec![p(
            "trend.count",
            &[("op", o.kind.clone()), ("on", o.on.clone())],
        )],
        Some(o) => crate::why::one_of(&o.kind, &o.on),
        None if figure == "own" => vec![p("trend.own", &[])],
        None if figure == "total" => vec![p("trend.total", &[])],
        None => vec![p("trend.again", &[])],
    };
    let now = values.iter().flatten().next_back().copied().unwrap_or(0.0);
    let last = values.len() - 1;
    out.push(match worse {
        Some(w) if w.steadily => p(
            "trend.steadily",
            &[
                ("from", value(figure, w.from)),
                ("to", value(figure, w.to)),
                ("runs", (last - w.run + 1).to_string()),
            ],
        ),
        Some(w) => {
            let ago = last - w.run;
            p(
                match (figure, ago) {
                    // (more calls may be more work: not said to be worse)
                    ("count", 0) => "trend.more.now",
                    ("count", _) => "trend.more",
                    (_, 0) => "trend.worse.now",
                    _ => "trend.worse",
                },
                &[
                    ("from", value(figure, w.from)),
                    ("to", value(figure, w.to)),
                    ("n", ago.to_string()),
                    ("s", plural(ago)),
                ],
            )
        }
        None => p("trend.steady", &[("to", value(figure, now))]),
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(each: usize, own: f64) -> RunPoint {
        RunPoint {
            requests: each * 3,
            own_ms: Some(own),
            operations: vec![OperationPoint {
                kind: "commits".into(),
                on: "b/orders".into(),
                count: 3,
                requests: each * 3,
                median_requests: each,
            }],
            ..Default::default()
        }
    }

    fn of(each: &[usize]) -> Trend {
        let runs: Vec<RunPoint> = each.iter().map(|n| run(*n, 50.0)).collect();
        trends(&runs).remove(0)
    }

    #[test]
    fn the_run_one_operation_takes_more_from() {
        let t = of(&[10, 11, 10, 24, 25, 24]);
        let w = t.worse.unwrap();
        assert_eq!((w.run, w.from, w.to, w.steadily), (3, 10.0, 24.0, false));
        assert_eq!(
            t.text,
            "requests for 1 commit to b/orders: 10 → 24, worse since 2 runs ago"
        );
        // the newest alone
        assert_eq!(of(&[10, 10, 24]).worse.unwrap().run, 2);
        // one slow run that came back, noise, and better: not worse
        for fine in [&[10, 40, 10][..], &[10, 11, 10, 11], &[24, 10, 10]] {
            assert_eq!(of(fine).worse, None, "{fine:?}");
        }
    }

    #[test]
    fn a_little_more_every_run_is_said_as_that() {
        let t = of(&[40, 44, 48, 52, 56, 60, 64, 68]);
        assert!(t.worse.unwrap().steadily);
        assert_eq!(
            t.text,
            "requests for 1 commit to b/orders: 40 → 68, a little more every run over 8 runs"
        );
    }

    #[test]
    fn calls_of_one_request_are_counted_by_the_run() {
        let runs: Vec<RunPoint> = [12, 12, 36]
            .map(|n| RunPoint {
                requests: n,
                operations: vec![OperationPoint {
                    kind: "GetObject".into(),
                    on: "b/in".into(),
                    count: n,
                    requests: n,
                    median_requests: 1,
                }],
                ..Default::default()
            })
            .into();
        let t = trends(&runs).remove(0);
        assert_eq!(t.figure, "count");
        assert_eq!(
            t.text,
            "GetObject under b/in/ in a run: 12 → 36, more since this run"
        );
    }

    #[test]
    fn a_kind_a_run_did_not_do_is_no_zero() {
        let mut runs: Vec<RunPoint> = [10, 10, 10].map(|n| run(n, 50.0)).into();
        runs[1].operations.clear();
        let t = trends(&runs).remove(0);
        assert_eq!(t.values, [Some(10.0), None, Some(10.0)]);
        assert_eq!(t.worse, None);
        assert_eq!(trends(&runs[..1]), []);
    }

    #[test]
    fn own_time_is_worse_by_half_at_least() {
        let own = |v: &[f64]| {
            let runs: Vec<RunPoint> = v.iter().map(|o| run(10, *o)).collect();
            trends(&runs)
                .into_iter()
                .find(|t| t.figure == "own")
                .unwrap()
                .worse
        };
        assert_eq!(own(&[1000.0, 1300.0]), None);
        assert_eq!(own(&[20.0, 60.0]), None);
        assert_eq!(own(&[1000.0, 1100.0, 2400.0]).unwrap().run, 2);
    }
}
