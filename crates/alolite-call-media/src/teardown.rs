//! Tracks active call/media worker threads so desktop shutdown can wait
//! briefly for clean audio/camera teardown before process exit.

use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

static STATE: Mutex<usize> = Mutex::new(0);
static CV: Condvar = Condvar::new();

/// RAII guard representing one active media worker thread.
#[derive(Debug)]
pub struct ThreadGuard {
    _private: (),
}

/// Registers a media worker thread as active until the returned guard is dropped.
#[must_use]
pub fn track_thread() -> ThreadGuard {
    let mut count = STATE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    *count += 1;
    ThreadGuard { _private: () }
}

impl Drop for ThreadGuard {
    fn drop(&mut self) {
        let mut count = STATE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if *count > 0 {
            *count -= 1;
        }
        if *count == 0 {
            CV.notify_all();
        }
    }
}

/// Returns the current number of tracked active media threads.
#[must_use]
pub fn active_media_thread_count() -> usize {
    *STATE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Waits up to `timeout` for all tracked media threads to finish.
/// Returns `true` if all tracked threads exited within `timeout`, `false` on timeout.
pub fn wait_for_media_threads(timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    let mut count = STATE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    while *count > 0 {
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            return false;
        };
        if remaining.is_zero() {
            return false;
        }
        let (next, wait_res) = CV
            .wait_timeout(count, remaining)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        count = next;
        if *count == 0 {
            return true;
        }
        if wait_res.timed_out() {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn teardown_waits_for_tracked_thread_and_returns_true() {
        let guard = track_thread();
        assert!(active_media_thread_count() >= 1);
        let handle = std::thread::spawn(move || {
            let _g = guard;
            std::thread::sleep(Duration::from_millis(25));
        });
        assert!(wait_for_media_threads(Duration::from_secs(2)));
        assert_eq!(active_media_thread_count(), 0);
        handle.join().expect("tracked thread joins");
    }

    #[test]
    fn teardown_returns_false_on_timeout() {
        let _guard = track_thread();
        assert!(!wait_for_media_threads(Duration::from_millis(15)));
    }
}
