//! What a run says of itself as it goes: with `--live` a line of where the
//! program is and what it has sent; without, one only when nothing has
//! happened for a while, and where it is stuck.

use sonde_analysis::phrase::p;
use sonde_analysis::vitals::Now;

use crate::output;

/// Nothing for this long is said; then again each time it is this many
/// times as long.
const STUCK_S: f64 = 10.0;
const AGAIN: f64 = 6.0;
/// The part of a processor under which a program does nothing.
const IDLE: f64 = 0.05;
/// Its hook writes every two seconds at least, until the program's last
/// line has run.
const SILENT_S: f64 = 5.0;
/// Between two lines of `--live` where they are not written over one another.
const LIVE_EVERY_S: f64 = 5.0;

#[derive(Default)]
pub(super) struct Progress {
    /// When something last happened, and what was known then.
    since: f64,
    requests: u64,
    cpu_us: i64,
    place: Option<String>,
    /// When it is next said to be stuck.
    next: Option<f64>,
    /// When the last line of `--live` was said, and the requests then.
    said: (f64, u64),
}

/// How a line is to be written.
#[derive(Debug, PartialEq)]
pub(super) enum Say {
    /// In the place of the one before it.
    Over(String),
    Line(String),
}

/// What the run is at, read once a second.
pub(super) struct At<'a> {
    /// Seconds since it began.
    pub(super) s: f64,
    pub(super) requests: u64,
    /// The last request: `GetObject demo/a`.
    pub(super) last: Option<String>,
    pub(super) now: Option<&'a Now>,
    pub(super) live: bool,
    pub(super) terminal: bool,
}

impl Progress {
    pub(super) fn tick(&mut self, at: &At) -> Option<Say> {
        let cpu = at.now.map_or(self.cpu_us, |n| n.cpu_us);
        let place = at.now.and_then(|n| n.place.clone());
        // (a loop that wakes to look again uses a little: not something done)
        let worked = (cpu - self.cpu_us) as f64 / 1e6;
        let moved = at.requests != self.requests
            || place != self.place
            || worked > IDLE * (at.s - self.since).max(1.0);
        if moved {
            (self.since, self.requests, self.cpu_us) = (at.s, at.requests, cpu);
            self.place = place;
            self.next = Some(STUCK_S);
        }
        let quiet = at.s - self.since;
        if quiet >= self.next.unwrap_or(STUCK_S) {
            self.next = Some(quiet * AGAIN);
            return Some(Say::Line(self.stuck(quiet, at)));
        }
        if !at.live {
            return None;
        }
        let since = at.s - self.said.0;
        if !at.terminal && since < LIVE_EVERY_S {
            return None;
        }
        let rate = (at.requests - self.said.1) as f64 / since.max(1e-3);
        self.said = (at.s, at.requests);
        let mut line = format!(
            "sonde: {} · {} requests · {rate:.0}/s",
            output::duration(at.s * 1000.0),
            output::grouped(at.requests)
        );
        if let Some(l) = &at.last {
            line.push_str(&format!(" · {l}"));
        }
        if let Some(n) = at.now {
            line.push_str(&format!(" · {}", does(n)));
            if let Some(l) = &n.place {
                line.push_str(&format!(" at {l}"));
            }
        }
        Some(match at.terminal {
            true => Say::Over(line),
            false => Say::Line(line),
        })
    }

    fn stuck(&self, quiet: f64, at: &At) -> String {
        let mut line = format!(
            "sonde: nothing has happened for {}",
            output::duration(quiet * 1000.0)
        );
        match at.now {
            // (V8's samples come out between two turns: none does)
            Some(n) if n.turns && n.silent_s() > SILENT_S => {
                line.push_str(": a call holds the program's thread, and its event loop with it");
            }
            Some(n) if n.silent_s() > SILENT_S => {
                line.push_str(": the program's last line has run, and it has not exited");
            }
            Some(n) => {
                line.push_str(&format!(": the program is {}", does(n)));
                if let Some(l) = &n.place {
                    line.push_str(&format!(" at {l}"));
                }
            }
            None => {}
        }
        line.push_str(&format!(
            " · {} request{} so far",
            output::grouped(at.requests),
            if at.requests == 1 { "" } else { "s" }
        ));
        line
    }
}

fn does(n: &Now) -> String {
    use sonde_analysis::vitals::Doing::*;
    let key = match n.doing {
        Unsaid => "whole.state.waiting",
        Computing => "whole.state.computing",
        Loading => "whole.state.loading",
        Sleeping => "whole.state.sleeping",
        Threads => "whole.state.threads",
        Network => "live.network",
        Children => "whole.state.children",
        Client => "whole.state.client",
    };
    p(key, &[]).en()
}

#[cfg(test)]
mod tests {
    use super::*;
    use sonde_analysis::vitals::Doing;

    fn now(doing: Doing, place: &str, cpu_us: i64) -> Now {
        let mut n = Now::new();
        (n.doing, n.place, n.cpu_us) = (doing, Some(place.into()), cpu_us);
        n
    }

    fn at<'a>(s: f64, requests: u64, now: &'a Now, live: bool) -> At<'a> {
        At {
            s,
            requests,
            last: Some("GetObject demo/a".into()),
            now: Some(now),
            live,
            terminal: false,
        }
    }

    #[test]
    fn a_program_that_gets_nothing_done_is_said_once_and_then_seldom() {
        let mut p = Progress::default();
        let n = now(Doing::Sleeping, "etl.py:12 nap", 1000);
        assert_eq!(p.tick(&at(1.0, 5, &n, false)), None);
        let said: Vec<(usize, Say)> = (2..100)
            .filter_map(|s| Some((s, p.tick(&at(s as f64, 5, &n, false))?)))
            .collect();
        assert_eq!(said.iter().map(|s| s.0).collect::<Vec<_>>(), [11, 61]);
        assert_eq!(
            said[0].1,
            Say::Line("sonde: nothing has happened for 10.0 s: the program is sleeping at etl.py:12 nap · 5 requests so far".into())
        );
        // a request: something happened
        assert_eq!(p.tick(&at(100.0, 6, &n, false)), None);
        assert_eq!(p.tick(&at(109.0, 6, &n, false)), None);
        assert!(p.tick(&at(110.0, 6, &n, false)).is_some());
    }

    #[test]
    fn a_program_that_computes_is_not_stuck() {
        let mut p = Progress::default();
        for s in 1..60 {
            let n = now(Doing::Computing, "etl.py:3 f", s * 900_000);
            assert_eq!(p.tick(&at(s as f64, 0, &n, false)), None);
        }
    }

    #[test]
    fn live_says_where_it_is_every_few_seconds() {
        let mut p = Progress::default();
        let n = now(Doing::Computing, "etl.py:3 f", 0);
        assert_eq!(p.tick(&at(1.0, 10, &n, true)), None);
        assert_eq!(
            p.tick(&at(5.0, 100, &n, true)),
            Some(Say::Line(
                "sonde: 5.00 s · 100 requests · 20/s · GetObject demo/a · computing at etl.py:3 f"
                    .into()
            ))
        );
    }
}
