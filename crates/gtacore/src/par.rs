//! Work spread over the processor's threads, with the results in the order of the input (DECISIONS 126): what is written
//! is the same whatever the number of threads. `GTASATOOL_THREADS=1` runs everything on one.
use std::collections::{HashMap, VecDeque};
use std::hash::Hash;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard};

/// How many pieces of work a caller prepares at a time, so that a whole game's converted files need not be in memory.
pub const BATCH: usize = 512;

pub fn threads() -> usize {
    static N: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *N.get_or_init(|| {
        let asked = std::env::var("GTASATOOL_THREADS").ok().and_then(|v| v.trim().parse::<usize>().ok()).filter(|&n| n > 0);
        asked.unwrap_or_else(|| std::thread::available_parallelism().map_or(1, usize::from)).min(64)
    })
}

/// `f` of every item, in order. A panic in `f` goes on in the caller.
pub fn map<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let n = threads().min(items.len());
    if n <= 1 {
        return items.iter().map(f).collect();
    }
    let next = AtomicUsize::new(0);
    let mut out: Vec<Option<R>> = Vec::with_capacity(items.len());
    out.resize_with(items.len(), || None);
    std::thread::scope(|s| {
        let work: Vec<_> = (0..n)
            .map(|_| {
                s.spawn(|| {
                    let mut mine = Vec::new();
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        let Some(item) = items.get(i) else { return mine };
                        mine.push((i, f(item)));
                    }
                })
            })
            .collect();
        for w in work {
            match w.join() {
                Ok(mine) => mine.into_iter().for_each(|(i, r)| out[i] = Some(r)),
                Err(e) => std::panic::resume_unwind(e),
            }
        }
    });
    out.into_iter().map(|r| r.expect("every item was worked on")).collect()
}

/// `map` for work that writes files: items of one `key` go to one thread in their order, so the last of them wins as it does
/// without threads.
pub fn map_by<T: Sync, K: Eq + Hash, R: Send>(items: &[T], key: impl Fn(&T) -> K, f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let mut group_of: HashMap<K, usize> = HashMap::new();
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for (i, item) in items.iter().enumerate() {
        let g = *group_of.entry(key(item)).or_insert(groups.len());
        if g == groups.len() {
            groups.push(Vec::new());
        }
        groups[g].push(i);
    }
    let done = map(&groups, |g| g.iter().map(|&i| (i, f(&items[i]))).collect::<Vec<_>>());
    let mut done: Vec<(usize, R)> = done.into_iter().flatten().collect();
    done.sort_by_key(|d| d.0);
    done.into_iter().map(|d| d.1).collect()
}

/// What the threads of `in_order` share.
struct Line<R> {
    /// The results that wait for their turn; the first is that of item `taken`.
    waiting: VecDeque<Option<R>>,
    /// The next item a thread works on, and the next one `each` gets.
    next: usize,
    taken: usize,
    /// `each` failed, or something panicked.
    stopped: bool,
}

/// Lets nobody wait for a thread that ended early.
struct StopOnDrop<'a, R>(&'a Mutex<Line<R>>, &'a Condvar);

impl<R> Drop for StopOnDrop<'_, R> {
    fn drop(&mut self) {
        lock(self.0).stopped = true;
        self.1.notify_all();
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// `f` of every item on all threads, while `each` gets the results on this one, in the order of the input. No more than
/// `ahead` results wait at a time. The first error of `each` ends the work.
pub fn in_order<T: Sync, R: Send, E>(items: &[T], ahead: usize, f: impl Fn(&T) -> R + Sync, mut each: impl FnMut(&T, R) -> Result<(), E>) -> Result<(), E> {
    let n = threads().min(items.len());
    if n <= 1 {
        return items.iter().try_for_each(|item| each(item, f(item)));
    }
    let line = Mutex::new(Line { waiting: VecDeque::new(), next: 0, taken: 0, stopped: false });
    let changed = Condvar::new();
    let work = || {
        let ended_early = StopOnDrop(&line, &changed);
        loop {
            let mut l = lock(&line);
            while !l.stopped && l.next < items.len() && l.next >= l.taken + ahead.max(1) {
                l = changed.wait(l).unwrap_or_else(|e| e.into_inner());
            }
            if l.stopped || l.next >= items.len() {
                break;
            }
            let i = l.next;
            l.next += 1;
            l.waiting.push_back(None);
            drop(l);
            let r = f(&items[i]);
            let mut l = lock(&line);
            let place = i - l.taken;
            l.waiting[place] = Some(r);
            drop(l);
            changed.notify_all();
        }
        std::mem::forget(ended_early);
    };
    std::thread::scope(|s| {
        (0..n).for_each(|_| drop(s.spawn(work)));
        let _ended = StopOnDrop(&line, &changed);
        for item in items {
            let mut l = lock(&line);
            let r = loop {
                if let Some(Some(_)) = l.waiting.front() {
                    break l.waiting.pop_front().flatten();
                }
                if l.stopped {
                    return Ok(()); // a thread panicked: the scope goes on with it
                }
                l = changed.wait(l).unwrap_or_else(|e| e.into_inner());
            };
            l.taken += 1;
            drop(l);
            changed.notify_all();
            if let Some(r) = r {
                each(item, r)?;
            }
        }
        Ok(())
    })
}

/// A key for `map_by` that is equal for all the spellings Windows takes for one file name.
pub fn file_key(name: &str) -> String {
    name.trim_end_matches(['.', ' ']).to_uppercase().to_lowercase()
}

#[cfg(test)]
mod tests {
    #[test]
    fn items_of_one_key_run_in_their_order() {
        let items: Vec<usize> = (0..3000).collect();
        let last = std::sync::Mutex::new(vec![0; 7]);
        let got = super::map_by(&items, |i| i % 7, |&i| {
            let before = std::mem::replace(&mut last.lock().unwrap()[i % 7], i);
            assert!(before <= i);
            i
        });
        assert_eq!(got, items);
        assert_eq!(super::file_key("Wall.DFF"), super::file_key("wall.dff. "));
        assert_ne!(super::file_key("wall.dff"), super::file_key("wall1.dff"));
    }

    #[test]
    fn results_come_in_order_and_few_wait() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let items: Vec<usize> = (0..3000).collect();
        let (begun, mut got) = (AtomicUsize::new(0), Vec::new());
        let slow = |&i: &usize| {
            begun.fetch_add(1, Ordering::SeqCst);
            (0..(i % 7) * 300).fold(i, |a, _| std::hint::black_box(a))
        };
        let done: Result<(), ()> = super::in_order(&items, 20, slow, |&i, r| {
            assert_eq!(i, r);
            got.push(r);
            assert!(begun.load(Ordering::SeqCst) <= got.len() + 20);
            Ok(())
        });
        assert_eq!((done, got), (Ok(()), items.clone()));
        // the first error ends it
        let mut seen = 0;
        let failed = super::in_order(&items, 20, |&i| i, |_, r| {
            seen += 1;
            if r == 100 { Err(r) } else { Ok(()) }
        });
        assert_eq!((failed, seen), (Err(100), 101));
    }

    #[test]
    fn a_panic_ends_in_order() {
        let items: Vec<usize> = (0..200).collect();
        let run = || super::in_order(&items, 4, |&i| assert!(i != 50), |_, _| Ok::<(), ()>(()));
        assert!(std::panic::catch_unwind(run).is_err());
    }

    #[test]
    fn keeps_the_order() {
        let items: Vec<usize> = (0..5000).collect();
        // uneven work, so the threads finish out of order
        let got = super::map(&items, |&i| (0..(i % 7) * 500).fold(i, |a, _| std::hint::black_box(a)));
        assert_eq!(got, items);
        assert!(super::map(&[] as &[u8], |&b| b).is_empty());
    }
}
