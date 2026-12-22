//! Where a trial ends its program: just after the store made one write,
//! before the program is told ([`Crash`]). What a run killed there leaves,
//! and what the same command run again makes of it, is a trial of the data
//! (`sonde run --trial=crash`).
//!
//! The write's answer is never given, no request after it is sent on, and
//! those already with the store are let finish: the program is then ended
//! with nothing on its way, so what its requests say it left is what the
//! store has.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use reqlog::Record;
use tokio::sync::Notify;

/// Which write to stop at.
type At = Box<dyn Fn(&Record) -> bool + Send + Sync>;

pub struct Crash {
    /// Asked of each write the store made, in the order they were made.
    at: At,
    fired: AtomicBool,
    told: Notify,
    /// Requests on their way to the store or back.
    busy: AtomicUsize,
}

/// A request on its way ([`Crash::enter`]).
pub(crate) struct Busy<'a>(&'a Crash);

impl Drop for Busy<'_> {
    fn drop(&mut self) {
        self.0.busy.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Crash {
    pub fn new(at: impl Fn(&Record) -> bool + Send + Sync + 'static) -> Self {
        Crash {
            at: Box::new(at),
            fired: AtomicBool::new(false),
            told: Notify::new(),
            busy: AtomicUsize::new(0),
        }
    }

    /// Whether the write came: the program is to be ended.
    pub fn fired(&self) -> bool {
        self.fired.load(Ordering::SeqCst)
    }

    /// Waits for the write, then for what else is on its way to be answered
    /// (`patience` at most).
    pub async fn reached(&self, patience: Duration) {
        loop {
            let told = self.told.notified();
            if self.fired() {
                break;
            }
            told.await;
        }
        let until = tokio::time::Instant::now() + patience;
        while self.busy.load(Ordering::SeqCst) > 0 && tokio::time::Instant::now() < until {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    /// Lets a request in: none for one that comes after the write, which is
    /// not answered.
    pub(crate) fn enter(&self) -> Option<Busy<'_>> {
        self.busy.fetch_add(1, Ordering::SeqCst);
        let busy = Busy(self);
        (!self.fired()).then_some(busy)
    }

    /// Whether the program is to be ended at this write, which the store made.
    pub(crate) fn hits(&self, r: &Record) -> bool {
        !self.fired() && (self.at)(r)
    }

    pub(crate) fn fire(&self) {
        self.fired.store(true, Ordering::SeqCst);
        self.told.notify_waiters();
    }
}
