//! What of an analysis needs nothing of the rest, worked out at once: a
//! large run's (53.0: a million requests took half a minute, on one core of
//! the machine's). What each says is the same in any order.

use std::sync::{Condvar, Mutex};

/// The requests past which threads are worth their start.
const WORTH: usize = 10_000;
/// The most parts at once.
const MOST: usize = 4;
/// What the parts at once may hold among them, in bytes a request: what
/// each makes and lets go adds up, and a million requests are to take no
/// more memory than one part after another did (53.0: 380 MiB without
/// this, 345 before).
const ROOM: usize = 28;

pub(crate) type Part<'a> = Box<dyn FnOnce() + Send + 'a>;

/// Does `parts`, at once where the run of `requests` is large, taken in
/// their order: the longest first ends soonest.
pub(crate) fn all(requests: usize, parts: Vec<Part>) {
    within(requests, parts.into_iter().map(|p| (0, p)).collect());
}

/// [`all`], of parts that say what they hold at their most, in bytes a
/// request (as measured at a million): one waits while those begun leave it
/// no [`ROOM`], and the next that has it goes first.
pub(crate) fn within(requests: usize, parts: Vec<(usize, Part)>) {
    let workers = match requests >= WORTH {
        true => std::thread::available_parallelism().map_or(1, |n| n.get().min(MOST)),
        false => 1,
    }
    .min(parts.len());
    if workers < 2 {
        parts.into_iter().for_each(|(_, p)| p());
        return;
    }
    // (what is held, and the parts not begun)
    let state = Mutex::new((0usize, parts));
    let ended = Condvar::new();
    /// Gives back what a part held, however it ends: no other waits for one that failed.
    struct Holds<'s, 'a>(
        usize,
        &'s Mutex<(usize, Vec<(usize, Part<'a>)>)>,
        &'s Condvar,
    );
    impl Drop for Holds<'_, '_> {
        fn drop(&mut self) {
            self.1.lock().unwrap_or_else(|e| e.into_inner()).0 -= self.0;
            self.2.notify_all();
        }
    }
    let work = || {
        let mut now = state.lock().unwrap_or_else(|e| e.into_inner());
        while !now.1.is_empty() {
            let held = now.0;
            // (one that holds more than there is room for goes alone)
            let fits = |w: usize| w == 0 || held == 0 || held + w <= ROOM;
            let Some(at) = now.1.iter().position(|(w, _)| fits(*w)) else {
                now = ended.wait(now).unwrap_or_else(|e| e.into_inner());
                continue;
            };
            let (holds, part) = now.1.remove(at);
            now.0 += holds;
            drop(now);
            let given_back = Holds(holds, &state, &ended);
            part();
            drop(given_back);
            now = state.lock().unwrap_or_else(|e| e.into_inner());
        }
    };
    std::thread::scope(|s| {
        for _ in 1..workers {
            s.spawn(work);
        }
        work();
    });
}

/// Names what each part comes to: `parts! { requests; a = …; b [holds] = …; }`
/// (`holds`: [`within`]).
macro_rules! parts {
    ($requests:expr; $($name:ident $([$holds:literal])? = $work:expr;)+) => {
        $(let mut $name = None;)+
        $crate::at_once::within(
            $requests,
            vec![$((0 $(+ $holds)?, Box::new(|| $name = Some($work)) as $crate::at_once::Part),)+],
        );
        $(#[allow(unused_mut)]
        let mut $name = $name.expect("every part is done");)+
    };
}
pub(crate) use parts;

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn parts_at_once_hold_no_more_than_there_is_room_for() {
        let (held, most, done) = (
            AtomicUsize::new(0),
            AtomicUsize::new(0),
            AtomicUsize::new(0),
        );
        let parts = [20, 0, 18, 12, 40, 5, 0, 10]
            .map(|w| {
                let (held, most, done) = (&held, &most, &done);
                let part = move || {
                    let now = held.fetch_add(w, Ordering::SeqCst) + w;
                    most.fetch_max(now, Ordering::SeqCst);
                    std::thread::sleep(std::time::Duration::from_millis(3));
                    held.fetch_sub(w, Ordering::SeqCst);
                    done.fetch_add(1, Ordering::SeqCst);
                };
                (w, Box::new(part) as super::Part)
            })
            .into();
        super::within(super::WORTH, parts);
        // (the one of 40 alone, every other within the room)
        assert_eq!(done.into_inner(), 8);
        assert!(most.into_inner() <= 40);
    }

    #[test]
    fn every_part_is_done_once_whatever_the_size() {
        for n in [0, super::WORTH] {
            let list = [1, 2, 3];
            parts! { n;
                sum = list.iter().sum::<i32>();
                last = list.last().copied();
                text = format!("{list:?}");
            }
            assert_eq!((sum, last, text.as_str()), (6, Some(3), "[1, 2, 3]"));
        }
    }
}
