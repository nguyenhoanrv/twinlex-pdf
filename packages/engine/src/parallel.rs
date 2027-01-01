//! Work on threads of its own, for calls that block.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex, PoisonError};

use sysinfo::{MemoryRefreshKind, System};

/// What the work on one picture of a page may take, with the models it shares with the others.
const MEMORY_FOR_PAGE: u64 = 3 << 30;

/// How many pages are worked on at once when each needs its whole picture: up to four, fewer on a machine with little memory.
pub fn pages_at_once() -> usize {
    static COUNT: LazyLock<usize> = LazyLock::new(|| {
        let Ok(mut system) = System::new() else { return 1 };
        system.refresh_memory_specifics(MemoryRefreshKind::nothing().with_ram());
        pages_in(system.total_memory())
    });
    *COUNT
}

fn pages_in(memory: u64) -> usize {
    (memory / MEMORY_FOR_PAGE).clamp(1, 4) as usize
}

/// `work` applied to every item on up to `workers` threads; the results in the order of the items. After an error no new item is started,
/// and the first error is returned.
pub fn map<T: Sync, R: Send, E: Send>(items: &[T], workers: usize, work: impl Fn(&T) -> Result<R, E> + Sync) -> Result<Vec<R>, E> {
    let (next, failed) = (AtomicUsize::new(0), AtomicBool::new(false));
    let done: Mutex<Vec<(usize, Result<R, E>)>> = Mutex::default();
    std::thread::scope(|scope| {
        for _ in 0..workers.clamp(1, items.len().max(1)) {
            scope.spawn(|| {
                while !failed.load(Ordering::Acquire) {
                    let at = next.fetch_add(1, Ordering::Relaxed);
                    let Some(item) = items.get(at) else { break };
                    let result = work(item);
                    if result.is_err() {
                        failed.store(true, Ordering::Release);
                    }
                    done.lock().unwrap_or_else(PoisonError::into_inner).push((at, result));
                }
            });
        }
    });
    let mut done = done.into_inner().unwrap_or_else(PoisonError::into_inner);
    done.sort_unstable_by_key(|(at, _)| *at);
    done.into_iter().map(|(_, result)| result).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_small_machine_works_on_fewer_pages() {
        assert_eq!([0, 4, 8, 12, 16, 64].map(|gb| pages_in(gb << 30)), [1, 1, 2, 4, 4, 4]);
        assert!((1..=4).contains(&pages_at_once()));
    }
}
