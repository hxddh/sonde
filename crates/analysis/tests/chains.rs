//! What a run saves without some requests, its chains of requests timed
//! again (35.0): runs a program of workers would make, each request sent
//! when the one before it on its worker is answered and the worker's own
//! work after it is done, against the same program run again without them.
//! One after another, the time of the requests that go is saved; eight
//! workers taking jobs from one queue save about an eighth of it.

use chrono::DateTime;
use reqlog::Record;
use sonde_analysis::depth::MODELLED;
use sonde_analysis::profile::RequestPrices;
use sonde_analysis::view::Analysis;

/// A request at `start_us`, `ms` long.
fn rec(id: u64, start_us: i64, ms: f64, method: &str, key: &str) -> Record {
    Record {
        id,
        time: DateTime::from_timestamp_micros(1_700_000_000_000_000 + start_us).unwrap(),
        method: method.into(),
        kind: if method == "HEAD" {
            "HeadObject"
        } else {
            "GetObject"
        }
        .into(),
        bucket: Some("b".into()),
        key: Some(key.into()),
        status: Some(200),
        latency_ms: ms,
        response_bytes: Some(if method == "HEAD" { 0 } else { 4096 }).into(),
        ..Default::default()
    }
}

/// A phase of a program: `jobs` jobs, each a HEAD then a GET of its own
/// object, taken in turn from one queue by `workers` workers, each worker
/// `think_us` of its own work before each request.
struct Phase {
    workers: usize,
    jobs: usize,
}

/// The program run (its records, from `id` 1) and its time to the last
/// answer, in ms; `heads` false runs it without its HEADs (their work
/// before them kept).
fn run(phases: &[Phase], think_us: i64, heads: bool) -> (Vec<Record>, f64) {
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    let mut rand = |lo: i64, hi: i64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        lo + (seed % (hi - lo) as u64) as i64
    };
    let (mut records, mut now, mut job) = (Vec::new(), 0i64, 0usize);
    for phase in phases {
        // the workers start when the phase before ended
        let mut free = vec![now; phase.workers];
        for _ in 0..phase.jobs {
            let w = (0..free.len()).min_by_key(|&w| (free[w], w)).unwrap();
            let key = format!("d/{job}");
            let (head_us, get_us) = (rand(3_000, 8_000), rand(5_000, 20_000));
            let mut t = free[w] + think_us;
            if heads {
                records.push(rec(0, t, head_us as f64 / 1000.0, "HEAD", &key));
                t += head_us;
            }
            t += think_us;
            records.push(rec(0, t, get_us as f64 / 1000.0, "GET", &key));
            free[w] = t + get_us;
            job += 1;
        }
        now = free.into_iter().max().unwrap_or(now);
    }
    records.sort_by_key(|r| r.time);
    for (i, r) in records.iter_mut().enumerate() {
        r.id = i as u64 + 1;
    }
    (records, now as f64 / 1000.0)
}

/// The run without its HEADs as the analysis replays it (`simulated`), as
/// it is attributed (`savesMs`), and as the program saves it run again.
fn weighed(phases: &[Phase], think_us: i64) -> (f64, f64, f64, f64) {
    let (records, with) = run(phases, think_us, true);
    let (_, without) = run(phases, think_us, false);
    let header = sonde_analysis::run::RunHeader::new("e", "https://e", "us-east-1", None);
    let a = Analysis::of_records(&header, &records, &RequestPrices::default());
    let o = a
        .observations
        .iter()
        .find(|o| o.phrases[0].key == "obs.headget")
        .expect("HEAD then GET");
    let sim = o.simulated.expect("a replayed range");
    assert_eq!(sim.basis, MODELLED);
    eprintln!(
        "replayed {}–{} ms, attributed {} ms, saved {:.1} ms",
        sim.low,
        sim.high,
        o.saves_ms,
        with - without
    );
    (sim.low, sim.high, o.saves_ms, with - without)
}

/// About what the program saved: the most within a tenth of it, the least
/// within a fifth (the chains' uncertainty: which worker sent a request).
fn near(low: f64, high: f64, saved: f64) {
    assert!(
        low >= saved * 0.8 && (saved * 0.9..=saved * 1.1).contains(&high),
        "{low}–{high} against {saved}"
    );
}

#[test]
fn one_after_another_the_requests_time_is_saved() {
    let (low, high, attributed, saved) = weighed(
        &[Phase {
            workers: 1,
            jobs: 200,
        }],
        300,
    );
    near(low, high, saved);
    // as it is attributed: one at a time
    assert!((attributed - saved).abs() < saved * 0.01);
}

#[test]
fn eight_workers_save_about_an_eighth() {
    let (low, high, attributed, saved) = weighed(
        &[Phase {
            workers: 8,
            jobs: 2000,
        }],
        300,
    );
    near(low, high, saved);
    // about an eighth of the HEADs' own time
    let (records, _) = run(
        &[Phase {
            workers: 8,
            jobs: 2000,
        }],
        300,
        true,
    );
    let heads: f64 = records
        .iter()
        .filter(|r| r.method == "HEAD")
        .map(|r| r.latency_ms)
        .sum();
    assert!((saved / heads - 0.125).abs() < 0.02, "{}", saved / heads);
    // attributed, the workers' own work between requests is not counted
    // among them, which would say more than they save: the figure said is
    // held to the replayed range (36.0), within a tenth of what was saved
    assert!(
        attributed >= low && attributed <= high,
        "{attributed} {low}–{high}"
    );
    assert!(
        (attributed - saved).abs() < saved * 0.1,
        "{attributed} {saved}"
    );
}

#[test]
fn a_mix_saves_each_phase_its_own() {
    let phases = [
        Phase {
            workers: 1,
            jobs: 100,
        },
        Phase {
            workers: 8,
            jobs: 800,
        },
        Phase {
            workers: 1,
            jobs: 50,
        },
    ];
    let (low, high, _, saved) = weighed(&phases, 300);
    near(low, high, saved);
}

#[test]
fn requests_all_sent_at_once_save_none_of_their_time() {
    // an open loop: every request sent at the start, none waiting for another
    let records: Vec<Record> = (0..200u64)
        .flat_map(|i| {
            let key = format!("d/{i}");
            [
                rec(2 * i + 1, i as i64 * 10, 50.0, "HEAD", &key),
                rec(2 * i + 2, i as i64 * 10 + 5, 900.0, "GET", &key),
            ]
        })
        .collect();
    let header = sonde_analysis::run::RunHeader::new("e", "https://e", "us-east-1", None);
    let a = Analysis::of_records(&header, &records, &RequestPrices::default());
    let o = a
        .observations
        .iter()
        .find(|o| o.phrases[0].key == "obs.headget")
        .expect("HEAD then GET");
    // the last GET ends the run as it did
    let sim = o.simulated.expect("a replayed range");
    assert_eq!((sim.low, sim.high), (0.0, 0.0));
}

#[test]
fn workers_busy_with_their_own_work_save_less_than_attributed() {
    // each worker 6 ms of its own before each request: attributed, a
    // request's time is shared among those in flight, not the workers
    let (low, high, attributed, saved) = weighed(
        &[Phase {
            workers: 8,
            jobs: 2000,
        }],
        6000,
    );
    near(low, high, saved);
    // attributed alone it would be 1.3 times what is saved and more: said,
    // it is held to the replayed range (36.0)
    assert!(
        attributed >= low && attributed <= high,
        "{attributed} {low}–{high}"
    );
    assert!(
        (attributed - saved).abs() < saved * 0.1,
        "{attributed} {saved}"
    );
}
