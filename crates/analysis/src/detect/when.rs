use super::*;

// a log's moments (56.0): when what it says began

/// Whether the requests are an imported log's: who sent them is said.
pub(super) fn of_a_log(records: &[Record]) -> bool {
    records.iter().any(|r| r.requester().is_some())
}

/// A moment of a log, as its clock said it.
pub(super) fn clock(us: i64) -> String {
    chrono::DateTime::from_timestamp_micros(us)
        .map(|t| t.format("%Y-%m-%d %H:%M UTC").to_string())
        .unwrap_or_default()
}

/// The moment [`clock`] said.
pub(super) fn read(said: &str) -> Option<i64> {
    chrono::NaiveDateTime::parse_from_str(said, "%Y-%m-%d %H:%M UTC")
        .ok()
        .map(|t| t.and_utc().timestamp_micros())
}

/// The stretches a log is cut in to look for a beginning.
const STRETCHES: i64 = 48;
/// How many times as often is a beginning, and the events after it at least.
const TIMES: f64 = 4.0;
const AFTER: f64 = 20.0;

/// The moment from which `events` were many times as often among `all`
/// (those of the same senders: a day is busier than its night, and that is
/// no beginning), and how many times; none where there was no such moment.
/// 0 times: there were none before.
pub(super) fn began(events: &[i64], all: &[i64]) -> Option<(i64, f64)> {
    let (start, end) = (*all.iter().min()?, *all.iter().max()?);
    let long = ((end - start) / STRETCHES).max(600_000_000);
    let n = ((end - start) / long + 1) as usize;
    if n < 8 || (events.len() as f64) < AFTER {
        return None;
    }
    let count = |of: &[i64]| {
        let mut v = vec![0.0f64; n + 1];
        for t in of.iter().filter(|t| (start..=end).contains(*t)) {
            v[((t - start) / long) as usize + 1] += 1.0;
        }
        for i in 1..=n {
            v[i] += v[i - 1];
        }
        v
    };
    let (e, a) = (count(events), count(all));
    let likely = |k: f64, m: f64| if k > 0.0 { k * (k / m).ln() } else { 0.0 };
    // (the cut that tells the two best apart: three stretches each side)
    let (at, _) = (3..=n - 3)
        .filter(|i| a[*i] > 0.0 && a[n] > a[*i])
        .map(|i| (i, likely(e[i], a[i]) + likely(e[n] - e[i], a[n] - a[i])))
        .max_by(|x, y| x.1.total_cmp(&y.1))?;
    let (before, after) = (e[at] / a[at], (e[n] - e[at]) / (a[n] - a[at]));
    if e[n] - e[at] < AFTER || after < TIMES * before {
        return None;
    }
    let cut = start + at as i64 * long;
    let from = (events.iter().copied().filter(|t| *t >= cut).min())?;
    let times = if before > 0.0 { after / before } else { 0.0 };
    Some((from, times))
}

/// What a finding of a log says of when it began ([`began`]).
pub(super) fn say_began(o: &mut Observation, began: Option<(i64, f64)>) {
    let Some((from, times)) = began else { return };
    o.phrases.push(match times > 0.0 {
        true => p(
            "obs.since",
            &[("from", clock(from)), ("times", format!("{times:.0}"))],
        ),
        false => p("obs.since.new", &[("from", clock(from))]),
    });
    o.text = crate::phrase::en(&o.phrases);
}
