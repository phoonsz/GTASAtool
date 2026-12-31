//! Work spread over the processor's threads, with the results in the order of the input (DECISIONS 126): what is written
//! is the same whatever the number of threads. How many of them work follows what the other programs of the computer leave
//! free, all the time (DECISIONS 150); `GTASATOOL_THREADS=n` asks for exactly n instead.
use std::collections::{HashMap, VecDeque};
use std::hash::Hash;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard};

/// How many pieces of work a caller prepares at a time, so that a whole game's converted files need not be in memory.
pub const BATCH: usize = 512;

fn asked() -> Option<usize> {
    static N: std::sync::OnceLock<Option<usize>> = std::sync::OnceLock::new();
    *N.get_or_init(|| std::env::var("GTASATOOL_THREADS").ok().and_then(|v| v.trim().parse::<usize>().ok()).filter(|&n| n > 0))
}

pub fn threads() -> usize {
    static N: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *N.get_or_init(|| asked().unwrap_or_else(|| std::thread::available_parallelism().map_or(1, usize::from)).min(64))
}

/// How many of `cores` to use while other programs keep `others` of them busy: all but those. A computer nobody uses is busy
/// with about one and a half itself (virus scanner, the disk's own work for this program): those do not count. Never none.
fn share(cores: usize, others: f64) -> usize {
    if others < 1.5 {
        return cores.max(1);
    }
    cores.saturating_sub(others.round() as usize).max(1)
}

/// Processor time so far, in one unit: (all cores, all cores doing nothing, this program). None: not known here.
#[cfg(windows)]
fn times() -> Option<(u64, u64, u64)> {
    use std::ffi::c_void;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetSystemTimes(idle: *mut u64, kernel: *mut u64, user: *mut u64) -> i32;
        fn GetCurrentProcess() -> *mut c_void;
        fn GetProcessTimes(process: *mut c_void, created: *mut u64, ended: *mut u64, kernel: *mut u64, user: *mut u64) -> i32;
    }
    let (mut idle, mut kernel, mut user, mut own_kernel, mut own_user, mut unused) = (0, 0, 0, 0, 0, [0u64; 2]);
    let [created, ended] = &mut unused;
    // SAFETY: each pointer is that of a FILETIME-sized number of this function; the handle needs no closing
    let ok = unsafe {
        GetSystemTimes(&mut idle, &mut kernel, &mut user) != 0
            && GetProcessTimes(GetCurrentProcess(), created, ended, &mut own_kernel, &mut own_user) != 0
    };
    ok.then_some((kernel + user, idle, own_kernel + own_user)) // the kernel's time contains the idle time
}

#[cfg(not(windows))]
fn times() -> Option<(u64, u64, u64)> {
    None
}

struct Look {
    at: std::time::Instant,
    times: Option<(u64, u64, u64)>,
    others: f64,
}
static LAST: Mutex<Option<Look>> = Mutex::new(None);

/// To be called when the program starts: the first look at what the others use, and this program steps behind them, so that
/// they get their cores at once when they need more.
pub fn begin() {
    if asked().is_none() {
        *lock(&LAST) = Some(Look { at: std::time::Instant::now(), times: times(), others: 0.0 });
        behind_others();
    }
}

#[cfg(windows)]
fn behind_others() {
    use std::ffi::c_void;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn GetPriorityClass(process: *mut c_void) -> u32;
        fn SetPriorityClass(process: *mut c_void, class: u32) -> i32;
    }
    // SAFETY: plain numbers and this process; from normal (0x20) to below normal (0x4000), a class somebody chose stays
    unsafe {
        if GetPriorityClass(GetCurrentProcess()) == 0x20 {
            SetPriorityClass(GetCurrentProcess(), 0x4000);
        }
    }
}

#[cfg(not(windows))]
fn behind_others() {}

/// Before a longer piece of work starts: long enough after `begin` to know what the others use.
fn first_look(items: usize) {
    const ENOUGH: u128 = 50;
    static DONE: std::sync::Once = std::sync::Once::new();
    if items < 64 || asked().is_some() {
        return;
    }
    DONE.call_once(|| {
        let since = lock(&LAST).as_ref().map(|l| l.at.elapsed().as_millis());
        let Some(since) = since else { return };
        if since < ENOUGH {
            std::thread::sleep(std::time::Duration::from_millis((ENOUGH - since) as u64));
        }
        if since < 250 {
            look(true);
        }
    });
}

/// The number of threads that may work now, looked at again every quarter of a second.
fn allowed() -> usize {
    look(false)
}

fn look(at_once: bool) -> usize {
    static NOW: AtomicUsize = AtomicUsize::new(usize::MAX);
    if asked().is_some() {
        return usize::MAX;
    }
    let Ok(mut last) = LAST.try_lock() else { return NOW.load(Ordering::Relaxed) };
    if !at_once && last.as_ref().is_some_and(|l| l.at.elapsed().as_millis() < 250) {
        return NOW.load(Ordering::Relaxed);
    }
    let new = times();
    let mut others = last.as_ref().map_or(0.0, |l| l.others);
    if let (Some((all, idle, own)), Some((all0, idle0, own0))) = (new, last.as_ref().and_then(|l| l.times)) {
        let all = all.saturating_sub(all0);
        if all > 0 {
            let busy = all.saturating_sub(idle.saturating_sub(idle0)).saturating_sub(own.saturating_sub(own0));
            let cores = std::thread::available_parallelism().map_or(1, usize::from);
            let now = busy as f64 / all as f64 * cores as f64;
            others = if at_once { now } else { (others + now) / 2.0 }; // half the last look: one short peak does not count
            NOW.store(share(cores, others), Ordering::Relaxed);
        }
    }
    *last = Some(Look { at: std::time::Instant::now(), times: new, others });
    NOW.load(Ordering::Relaxed)
}

/// Lets thread `n` rest while the other programs need its core, unless there is `nothing_left` to do. Thread 0 always works.
fn wait_for_room(n: usize, nothing_left: impl Fn() -> bool) {
    while n >= allowed().max(1) && !nothing_left() {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

/// `f` of every item, in order. A panic in `f` goes on in the caller.
pub fn map<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let n = threads().min(items.len());
    if n <= 1 {
        return items.iter().map(f).collect();
    }
    first_look(items.len());
    let next = AtomicUsize::new(0);
    let mut out: Vec<Option<R>> = Vec::with_capacity(items.len());
    out.resize_with(items.len(), || None);
    std::thread::scope(|s| {
        let work: Vec<_> = (0..n)
            .map(|n| {
                let (next, f) = (&next, &f);
                s.spawn(move || {
                    let mut mine = Vec::new();
                    loop {
                        wait_for_room(n, || next.load(Ordering::Relaxed) >= items.len());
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
    first_look(items.len());
    let line = Mutex::new(Line { waiting: VecDeque::new(), next: 0, taken: 0, stopped: false });
    let changed = Condvar::new();
    let work = |n: usize| {
        let ended_early = StopOnDrop(&line, &changed);
        loop {
            wait_for_room(n, || {
                let l = lock(&line);
                l.stopped || l.next >= items.len()
            });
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
        let work = &work;
        (0..n).for_each(|n| drop(s.spawn(move || work(n))));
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
    fn leaves_the_cores_others_use() {
        assert_eq!(super::share(12, 0.7), 12);
        assert_eq!(super::share(12, 3.4), 9);
        assert_eq!(super::share(12, 11.8), 1);
        assert_eq!(super::share(1, 0.9), 1);
        if let (Some(a), Some(b)) = (super::times(), { std::thread::sleep(std::time::Duration::from_millis(60)); super::times() }) {
            assert!(b.0 > a.0 && b.1 >= a.1 && b.2 >= a.2);
        }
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
