//! Ref-counted Windows 1 ms multimedia timer (`timeBeginPeriod(1)`) and
//! anti-EcoQoS (`ProcessPowerThrottling`) guard, active only while a voice/video
//! call or microphone test is running. On non-Windows platforms this is a zero-cost
//! no-op.

use std::sync::Mutex;

static TIMER_STATE: Mutex<usize> = Mutex::new(0);

/// RAII guard keeping the 1 ms media timer and high-performance power state
/// active for its lifetime.
#[derive(Debug)]
pub struct MediaTimerGuard {
    _private: (),
}

/// Acquires a reference to the 1 ms media timer and disables EcoQoS
/// throttling on Windows while at least one guard is alive.
#[must_use]
pub fn acquire() -> MediaTimerGuard {
    let mut count = TIMER_STATE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if *count == 0 {
        platform::enable();
    }
    *count += 1;
    MediaTimerGuard { _private: () }
}

impl Drop for MediaTimerGuard {
    fn drop(&mut self) {
        let mut count = TIMER_STATE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if *count > 0 {
            *count -= 1;
            if *count == 0 {
                platform::disable();
            }
        }
    }
}

/// Returns the number of active `MediaTimerGuard` references (for diagnostics/tests).
#[cfg(test)]
fn active_count() -> usize {
    *TIMER_STATE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(target_os = "windows")]
mod platform {
    use std::ffi::c_void;

    const TIMERR_NOERROR: u32 = 0;
    const PROCESS_POWER_THROTTLING: u32 = 4;
    const PROCESS_POWER_THROTTLING_CURRENT_VERSION: u32 = 1;
    const PROCESS_POWER_THROTTLING_EXECUTION_SPEED: u32 = 0x1;

    #[repr(C)]
    struct ProcessPowerThrottlingState {
        version: u32,
        control_mask: u32,
        state_mask: u32,
    }

    #[link(name = "winmm")]
    extern "system" {
        fn timeBeginPeriod(uPeriod: u32) -> u32;
        fn timeEndPeriod(uPeriod: u32) -> u32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn SetProcessInformation(
            hProcess: *mut c_void,
            ProcessInformationClass: u32,
            ProcessInformation: *const c_void,
            ProcessInformationSize: u32,
        ) -> i32;
    }

    pub(super) fn enable() {
        // SAFETY: `timeBeginPeriod(1)` is a process-wide Win32 multimedia timer call.
        let rc = unsafe { timeBeginPeriod(1) };
        if rc != TIMERR_NOERROR {
            alolite_common::logger::call_debug(&format!(
                "[DEBUG-call] timeBeginPeriod(1) returned {rc}"
            ));
        }

        let state = ProcessPowerThrottlingState {
            version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            control_mask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
            state_mask: 0,
        };
        // SAFETY: `GetCurrentProcess()` returns the pseudo-handle for the current process,
        // and `state` is a valid `ProcessPowerThrottlingState` struct of matching size.
        let ok = unsafe {
            SetProcessInformation(
                GetCurrentProcess(),
                PROCESS_POWER_THROTTLING,
                (&raw const state).cast::<c_void>(),
                u32::try_from(std::mem::size_of::<ProcessPowerThrottlingState>()).unwrap_or(12),
            )
        };
        if ok == 0 {
            alolite_common::logger::call_debug(
                "[DEBUG-call] SetProcessInformation(EcoQoS off) failed",
            );
        }
    }

    pub(super) fn disable() {
        let state = ProcessPowerThrottlingState {
            version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            control_mask: 0,
            state_mask: 0,
        };
        // SAFETY: Restores OS default power throttling policy for the current process.
        let _ = unsafe {
            SetProcessInformation(
                GetCurrentProcess(),
                PROCESS_POWER_THROTTLING,
                (&raw const state).cast::<c_void>(),
                u32::try_from(std::mem::size_of::<ProcessPowerThrottlingState>()).unwrap_or(12),
            )
        };
        // SAFETY: Balanced with the single `timeBeginPeriod(1)` call in `enable()`.
        let _ = unsafe { timeEndPeriod(1) };
    }
}

#[cfg(not(target_os = "windows"))]
mod platform {
    pub(super) fn enable() {}
    pub(super) fn disable() {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_timer_guard_refcounts_cleanly() {
        assert_eq!(active_count(), 0);
        let g1 = acquire();
        assert_eq!(active_count(), 1);
        let g2 = acquire();
        assert_eq!(active_count(), 2);
        drop(g1);
        assert_eq!(active_count(), 1);
        drop(g2);
        assert_eq!(active_count(), 0);
    }
}
