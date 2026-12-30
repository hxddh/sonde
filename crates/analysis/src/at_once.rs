//! What of an analysis needs nothing of the rest, worked out at once: a
//! large run's (53.0: a million requests took half a minute, on one core of
//! the machine's). What each says is the same in any order.

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

/// The requests past which threads are worth their start.
const WORTH: usize = 10_000;
/// The most parts at once: past it a part waits for the memory, not a core,
/// and what each holds as it goes adds up.
const MOST: usize = 4;

pub(crate) type Part<'a> = Box<dyn FnOnce() + Send + 'a>;

/// Does `parts`, at once where the run of `requests` is large, taken in
/// their order: the longest first ends soonest.
pub(crate) fn all(requests: usize, parts: Vec<Part>) {
    let workers = match requests >= WORTH {
        true => std::thread::available_parallelism().map_or(1, |n| n.get().min(MOST)),
        false => 1,
    }
    .min(parts.len());
    if workers < 2 {
        parts.into_iter().for_each(|p| p());
        return;
    }
    let parts: Vec<Mutex<Option<Part>>> = parts.into_iter().map(|p| Mutex::new(Some(p))).collect();
    let next = AtomicUsize::new(0);
    let work = || {
        while let Some(part) = parts.get(next.fetch_add(1, Ordering::Relaxed)) {
            // (each place is taken once)
            if let Some(p) = part.lock().unwrap_or_else(|e| e.into_inner()).take() {
                p();
            }
        }
    };
    std::thread::scope(|s| {
        for _ in 1..workers {
            s.spawn(work);
        }
        work();
    });
}

/// Names what each part comes to: `parts! { requests; a = …; b = …; }`.
macro_rules! parts {
    ($requests:expr; $($name:ident = $work:expr;)+) => {
        $(let mut $name = None;)+
        $crate::at_once::all($requests, vec![$(Box::new(|| $name = Some($work)),)+]);
        $(let $name = $name.expect("every part is done");)+
    };
}
pub(crate) use parts;

#[cfg(test)]
mod tests {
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
