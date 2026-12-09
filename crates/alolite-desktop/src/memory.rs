//! Linux glibc allocator tuning for a long-running desktop client that decodes media,
//! stickers, and OCR screenshots across worker threads. Other targets keep OS defaults.

/// How often freed glibc arena pages are handed back to the OS while running.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
const TRIM_INTERVAL: std::time::Duration = std::time::Duration::from_secs(30);

#[cfg(all(target_os = "linux", target_env = "gnu"))]
type TrimSignal = (std::sync::Mutex<bool>, std::sync::Condvar);

#[cfg(all(target_os = "linux", target_env = "gnu"))]
static TRIM_SIGNAL: std::sync::OnceLock<std::sync::Arc<TrimSignal>> = std::sync::OnceLock::new();

/// Applies glibc arena and Transparent Huge Pages tuning once at startup, before
/// spawning worker threads, and starts a low-overhead background `malloc_trim(0)` worker.
pub fn tune_allocator() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        static INIT: std::sync::Once = std::sync::Once::new();
        INIT.call_once(|| {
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

            let signal =
                std::sync::Arc::new((std::sync::Mutex::new(false), std::sync::Condvar::new()));
            let worker_signal = std::sync::Arc::clone(&signal);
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
}

/// Signals the background memory worker to run `malloc_trim(0)` promptly (for example
/// after hiding the window to tray or finishing a burst of image/OCR decoding).
pub fn request_trim() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    if let Some(signal) = TRIM_SIGNAL.get() {
        let (lock, condvar) = &**signal;
        let mut requested = lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *requested = true;
        condvar.notify_one();
    }
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn trim_now() {
    extern "C" {
        fn malloc_trim(pad: usize) -> i32;
    }
    // SAFETY: glibc's `malloc_trim` is thread-safe and only releases free heap pages.
    unsafe {
        malloc_trim(0);
    }
}
