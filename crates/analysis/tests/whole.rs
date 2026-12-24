//! A run's whole time, the ways through its program and each of its
//! processes, of a recorded Python program whose own are known
//! (`fixtures/python-paths.sonde`: 60 objects written, read by `orders` and
//! 20 of them by `customers`, a sleep of 1.5 s, then 3 processes that write
//! 15 each).

use sonde_analysis::profile::{RequestPrices, Run, compare_runs};
use sonde_analysis::run::RunFile;
use sonde_analysis::view::Analysis;
use sonde_analysis::vitals::Doing;
use sonde_analysis::whole::State;

fn recorded() -> RunFile {
    let at = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/python-paths.sonde"
    );
    RunFile::open(at.as_ref()).unwrap()
}

#[test]
fn the_parts_of_a_run_add_up_to_it_and_name_what_it_did() {
    let s = recorded();
    let a = Analysis::of(&s, &RequestPrices::default());
    let w = a.why.whole.expect("a program's whole time");
    let all: f64 = w.parts.iter().map(|p| p.ms).sum();
    assert!((all - w.ms).abs() < 1.0, "{all} of {}", w.ms);
    assert_eq!(Some(w.ms), s.header.program_ms);
    let part = |s: State| w.parts.iter().find(|p| p.state == s).unwrap();
    let nap = part(State::Sleeping);
    assert!((nap.ms - 1500.0).abs() < 25.0, "{nap:?}");
    assert_eq!(nap.lines[0].place, "etl.py:13 main");
    assert!(part(State::Store).ms > 1000.0);
    let quiet = w.quiet.expect("a stretch with nothing done");
    assert_eq!(
        (quiet.state, quiet.place.as_deref()),
        (State::Sleeping, Some("etl.py:13 main"))
    );
    // the pool's three, and what began them
    let sent: Vec<usize> = w.processes.iter().map(|p| p.requests).collect();
    assert_eq!(sent, [140, 15, 15, 15]);
    assert!(w.processes[1..].iter().all(|p| p.from_ms > 2500.0));
}

#[test]
fn a_shared_helpers_requests_are_its_callers() {
    let s = recorded();
    let a = Analysis::of(&s, &RequestPrices::default());
    let p = a.why.paths.expect("its ways");
    assert_eq!(
        p.text,
        "shared.py:3 fetch sent 80 of the 185 requests, 60 of them for etl.py:5 orders"
    );
    let under = |caller: &str| {
        let n = p.nodes.iter().find(|n| {
            n.place == "shared.py:3 fetch" && p.nodes[n.parent as usize].place.ends_with(caller)
        });
        n.unwrap().requests
    };
    assert_eq!((under(" orders"), under(" customers")), (60, 20));
    // a caller counts what it led to, and comes before it
    for (i, n) in p.nodes.iter().enumerate() {
        assert!(n.parent < i as i32);
        if n.parent >= 0 {
            assert!(p.nodes[n.parent as usize].requests >= n.requests);
        }
    }
    let (all, few) = (p.nodes.len(), p.clone().heaviest(5));
    assert_eq!((few.nodes.len(), few.more), (5, p.more + all - 5));
    for (i, n) in few.nodes.iter().enumerate() {
        let was = p.nodes.iter().find(|m| m.place == n.place).unwrap();
        assert!(n.parent < i as i32);
        let place = |of: &[sonde_analysis::whole::Node], at: i32| {
            usize::try_from(at).ok().map(|i| of[i].place.clone())
        };
        assert_eq!(place(&few.nodes, n.parent), place(&p.nodes, was.parent));
    }
}

#[test]
fn two_runs_are_held_against_each_other_step_by_step() {
    let s = recorded();
    let prices = RequestPrices::default();
    let before = Run::analysed(&s.header, &s.records, &s.vitals, &prices);
    let same = compare_runs(&before, &before);
    assert!(same.steps.iter().all(|s| s.moved == "same" && s.ms == 0.0));
    // the same without what `customers` read, and with a sleep half as long
    let mut after = before.clone();
    let was = before.went.iter().find(|w| w.kind == "sleeping").unwrap();
    for w in &mut after.went {
        if w.kind == "sleeping" {
            w.ms /= 2.0;
        }
    }
    after.went.retain(|w| w.kind != "loading");
    let c = compare_runs(&before, &after);
    let step = |kind: &str| c.steps.iter().find(|s| s.kind == kind).unwrap();
    assert_eq!(step("sleeping").moved, "faster");
    assert!((step("sleeping").ms + was.ms / 2.0).abs() < 0.2);
    assert_eq!(
        (step("loading").moved, &step("loading").after),
        ("gone", &None)
    );
    // what moved the most is first
    assert!(c.steps.windows(2).all(|w| w[0].ms.abs() >= w[1].ms.abs()));
}

#[test]
fn a_saving_counts_the_programs_work_beside_the_requests_and_is_no_more_than_the_run() {
    let s = recorded();
    let a = Analysis::of(&s, &RequestPrices::default());
    let d = &a.diagnoses[0];
    assert!(d.work_ms > 100.0, "{}", d.work_ms);
    let saved: f64 = a.diagnoses.iter().map(|d| d.saves_ms).sum();
    let wall = s.header.program_ms.unwrap();
    assert!(d.saves_ms > d.work_ms && saved < wall, "{saved}");
    // each request's work is one diagnosis's, and the whole plan's has it too
    let work: f64 = a.diagnoses.iter().map(|d| d.work_ms).sum();
    let all = a.what_if.expect("with the changes");
    assert!((all.work_ms - work).abs() < 0.2, "{} {work}", all.work_ms);
}

#[test]
fn what_lies_between_requests_a_package_sent_at_once_goes_with_them() {
    let mut s = recorded();
    s.records.sort_by_key(|r| r.time);
    // three of every four still out as the next is sent, as an event loop
    // sends them; after the fourth, the program's own work
    for i in (0..s.records.len() - 1).filter(|i| i % 4 != 3) {
        let next = s.records[i + 1].time - s.records[i].time;
        let ms = next.num_microseconds().unwrap() as f64 / 1000.0;
        if ms < 50.0 {
            s.records[i].latency_ms = s.records[i].latency_ms.max(ms + 0.5);
            // (its answer began as it ended)
            s.records[i].first_byte_ms = Some(s.records[i].latency_ms).into();
        }
    }
    let a = Analysis::of(&s, &RequestPrices::default());
    let d = a.diagnoses.iter().find(|d| d.work_ms > 0.0).unwrap();
    // the whole of these requests' time is waited no more, not what a chain
    // of them, each kept as long after the last as it was, is shorter by
    let gone = |id: &u64| (d.findings.iter()).any(|&i| a.observations[i].saved_ids.contains(id));
    let out: f64 = (s.records.windows(2).filter(|w| gone(&w[0].id)))
        .map(|w| {
            let next = (w[1].time - w[0].time).num_microseconds().unwrap() as f64 / 1000.0;
            w[0].latency_ms.min(next)
        })
        .sum();
    let waits = d.saves_ms - d.work_ms;
    // (a few are of the pool, which no look saw at work beside them)
    assert!(waits > out * 0.7 && waits < out * 1.05, "{waits} of {out}");
    let most = d.simulated.unwrap().high;
    assert!(most >= d.saves_ms, "{most} {}", d.saves_ms);
}

#[test]
fn a_run_with_requests_at_once_is_said_two_ways_on_a_farther_store() {
    let mut s = recorded();
    for r in &mut s.records {
        r.latency_ms /= 8.0;
        if let Some(first) = r.first_byte_ms.get() {
            r.first_byte_ms = Some(first / 8.0).into();
        }
    }
    let a = Analysis::of(&s, &RequestPrices::default());
    let far = a.why.at_store.expect("a near store's run, farther");
    // one after another but for the pool's 45, three at once: as its chains
    // go, each of the first 140 waits its 25 ms
    assert!(far.wall_ms > 140.0 * 25.0, "{}", far.wall_ms);
    if let Some(least) = far.least_ms {
        assert!(least < far.wall_ms * 0.85 && least >= s.header.program_ms.unwrap());
    }
}

/// A run still going has no end yet: it is as long as its program was seen,
/// so one stuck with no request out is stuck there, and says at which line.
#[test]
fn a_run_still_going_ends_where_its_program_was_last_seen() {
    let mut s = recorded();
    // as it was in its sleep: nothing after the last read
    let slept = {
        let a = Analysis::of(&s, &RequestPrices::default());
        a.why.whole.unwrap().quiet.unwrap()
    };
    s.header.program_ms = None;
    let first = s.records.iter().map(|r| r.time).min().unwrap();
    let until = first.timestamp_micros() + ((slept.from_ms + 1200.0) * 1000.0) as i64;
    s.records.retain(|r| r.time.timestamp_micros() < until);
    s.vitals.usage.retain(|u| u[0] < until);
    for p in s.vitals.processes.values_mut() {
        p.spans.retain(|x| x.from < until);
        if let Some(last) = p.spans.last_mut() {
            last.to = last.to.min(until);
        }
    }
    s.vitals.processes.retain(|_, p| !p.spans.is_empty());
    let a = Analysis::of(&s, &RequestPrices::default());
    let quiet = a.why.whole.unwrap().quiet.expect("it is stuck");
    assert_eq!(quiet.state, State::Sleeping);
    assert_eq!(quiet.place.as_deref(), Some("etl.py:13 main"));
    assert!((quiet.ms - 1200.0).abs() < 30.0, "{}", quiet.ms);
}

/// 44.0's hook said where a program was, not what it did there: its CPU
/// tells that, as it did in 44.0, at the lines it was seen at.
#[test]
fn a_run_of_44_is_said_by_its_cpu() {
    let mut s = recorded();
    for p in s.vitals.processes.values_mut() {
        for x in &mut p.spans {
            x.doing = Doing::Unsaid;
        }
    }
    let a = Analysis::of(&s, &RequestPrices::default());
    let whole = a.why.whole.unwrap();
    let ms = |st: State| {
        whole
            .parts
            .iter()
            .find(|p| p.state == st)
            .map_or(0.0, |p| p.ms)
    };
    assert!(ms(State::Computing) > 0.0, "{:?}", whole.parts);
    let lines = whole.parts.iter().find(|p| p.state == State::Computing);
    assert!(!lines.unwrap().lines.is_empty());
    // and `own` is what its CPU says, as of a program with no hook at all
    let own = a.why.own.unwrap().computing_ms;
    s.vitals.processes.clear();
    let bare = Analysis::of(&s, &RequestPrices::default());
    assert!(own.unwrap() > 0.0);
    assert_eq!(own, bare.why.own.unwrap().computing_ms);
}
