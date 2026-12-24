//! Work spread over the processor's threads, with the results in the order of the input (DECISIONS 126): what is written
//! is the same whatever the number of threads. `GTASATOOL_THREADS=1` runs everything on one.
use std::sync::atomic::{AtomicUsize, Ordering};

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

#[cfg(test)]
mod tests {
    #[test]
    fn keeps_the_order() {
        let items: Vec<usize> = (0..5000).collect();
        // uneven work, so the threads finish out of order
        let got = super::map(&items, |&i| (0..(i % 7) * 500).fold(i, |a, _| std::hint::black_box(a)));
        assert_eq!(got, items);
        assert!(super::map(&[] as &[u8], |&b| b).is_empty());
    }
}
