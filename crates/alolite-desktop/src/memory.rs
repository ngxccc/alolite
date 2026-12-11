//! Allocator tuning for `mimalloc` (`PAGE_COMMIT_ON_DEMAND`, `PURGE_DELAY = 0`, `mi_collect`)
//! and Linux glibc (`mallopt`, THP disable, `malloc_trim`) so burst allocations return pages promptly.

use std::sync::{Arc, Condvar, Mutex, Once, OnceLock};
use std::time::Duration;

/// How often freed allocator pages are handed back to the OS while running.
const TRIM_INTERVAL: Duration = Duration::from_secs(30);

type TrimSignal = (Mutex<bool>, Condvar);

static TRIM_SIGNAL: OnceLock<Arc<TrimSignal>> = OnceLock::new();

/// Applies `mimalloc` and (on Linux glibc) libc arena/THP tuning once at startup,
/// before spawning worker threads, and starts a low-overhead background trim worker.
pub fn tune_allocator() {
    static INIT: Once = Once::new();
    INIT.call_once(|| {
        // mimalloc v3 `mi_option_e` indices verified against `libmimalloc-sys` 0.1.49:
        // 15 = `mi_option_purge_delay`, 40 = `mi_option_page_commit_on_demand`.
        const MI_OPTION_PURGE_DELAY: libmimalloc_sys::mi_option_t = 15;
        const MI_OPTION_PAGE_COMMIT_ON_DEMAND: libmimalloc_sys::mi_option_t = 40;

        // SAFETY: `mi_option_set` configures global mimalloc options before worker threads
        // are spawned and takes integer option IDs/values with no pointers.
        unsafe {
            libmimalloc_sys::mi_option_set(MI_OPTION_PAGE_COMMIT_ON_DEMAND, 1);
            libmimalloc_sys::mi_option_set(MI_OPTION_PURGE_DELAY, 0);
        }

        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        {
            const M_MMAP_THRESHOLD: i32 = -3;
            const M_ARENA_MAX: i32 = -8;
            const PR_SET_THP_DISABLE: i32 = 41;

            extern "C" {
                fn mallopt(param: i32, value: i32) -> i32;
                fn prctl(option: i32, ...) -> i32;
            }

            // SAFETY: `mallopt` only configures glibc allocator thresholds before worker
            // threads are spawned; `PR_SET_THP_DISABLE` sets a process flag taking no pointers.
            unsafe {
                mallopt(M_MMAP_THRESHOLD, 256 * 1024);
                mallopt(M_ARENA_MAX, 4);
                prctl(PR_SET_THP_DISABLE, 1usize, 0usize, 0usize, 0usize);
            }
        }

        let signal = Arc::new((Mutex::new(false), Condvar::new()));
        let worker_signal = Arc::clone(&signal);
        if std::thread::Builder::new()
            .name("alolite-memory".into())
            .spawn(move || {
                let (lock, condvar) = &*worker_signal;
                loop {
                    let requested = lock
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    let (mut requested, _) = condvar
                        .wait_timeout_while(requested, TRIM_INTERVAL, |r| !*r)
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    *requested = false;
                    drop(requested);
                    trim_now();
                }
            })
            .is_ok()
        {
            #[allow(
                clippy::let_underscore_must_use,
                reason = "OnceLock is initialized inside std::sync::Once"
            )]
            let _ = TRIM_SIGNAL.set(signal);
        }
    });
}

/// Signals the background memory worker to purge freed heap pages promptly (for example
/// after hiding the window to tray or finishing a burst of image/OCR decoding).
pub fn request_trim() {
    if let Some(signal) = TRIM_SIGNAL.get() {
        let (lock, condvar) = &**signal;
        let mut requested = lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *requested = true;
        condvar.notify_one();
    }
}

fn trim_now() {
    // SAFETY: `mi_collect(true)` is thread-safe and eagerly purges freed mimalloc segments.
    unsafe {
        libmimalloc_sys::mi_collect(true);
    }

    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        extern "C" {
            fn malloc_trim(pad: usize) -> i32;
        }
        // SAFETY: glibc's `malloc_trim` is thread-safe and only releases free C-heap pages.
        unsafe {
            malloc_trim(0);
        }
    }
}
