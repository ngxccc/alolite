//! Optional developer heap profiler (`--features memprof`) wrapping `mimalloc`.
//!
//! Counts live bytes and allocations across 5 size classes with lock-free atomics,
//! and records thread name + backtrace for live allocations `>= 128 KiB`.
//! Not compiled into default builds.

use std::alloc::{GlobalAlloc, Layout};
use std::cell::Cell;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::Mutex;
use std::time::Duration;

const BIG_ALLOC_BYTES: usize = 128 * 1024;
const SIZE_CLASSES: [(&str, usize); 5] = [
    ("<1K", 1 << 10),
    ("1K-16K", 16 << 10),
    ("16K-128K", BIG_ALLOC_BYTES),
    ("128K-4M", 4 << 20),
    (">=4M", usize::MAX),
];

pub struct Prof;

static LIVE_BYTES: [AtomicIsize; 5] = [const { AtomicIsize::new(0) }; 5];
static LIVE_COUNT: [AtomicIsize; 5] = [const { AtomicIsize::new(0) }; 5];
static BIG_ALLOCS: Mutex<Option<HashMap<usize, (usize, String)>>> = Mutex::new(None);

thread_local! {
    static IN_PROFILER: Cell<bool> = const { Cell::new(false) };
}

fn size_class(size: usize) -> usize {
    SIZE_CLASSES
        .iter()
        .position(|(_, upper)| size < *upper)
        .unwrap_or(4)
}

fn track(ptr: *mut u8, size: usize) {
    let idx = size_class(size);
    LIVE_BYTES[idx].fetch_add(size as isize, Ordering::Relaxed);
    LIVE_COUNT[idx].fetch_add(1, Ordering::Relaxed);
    if size < BIG_ALLOC_BYTES || ptr.is_null() {
        return;
    }
    #[allow(
        clippy::let_underscore_must_use,
        reason = "TLS may already be torn down on thread exit"
    )]
    let _ = IN_PROFILER.try_with(|busy| {
        if busy.replace(true) {
            return;
        }
        let thread = std::thread::current()
            .name()
            .unwrap_or("unnamed")
            .to_owned();
        let trace = format!(
            "thread={thread}\n{}",
            std::backtrace::Backtrace::force_capture()
        );
        if let Ok(mut guard) = BIG_ALLOCS.lock() {
            guard
                .get_or_insert_with(HashMap::new)
                .insert(ptr as usize, (size, trace));
        }
        busy.set(false);
    });
}

fn untrack(ptr: *mut u8, size: usize) {
    let idx = size_class(size);
    LIVE_BYTES[idx].fetch_sub(size as isize, Ordering::Relaxed);
    LIVE_COUNT[idx].fetch_sub(1, Ordering::Relaxed);
    if size < BIG_ALLOC_BYTES || ptr.is_null() {
        return;
    }
    #[allow(
        clippy::let_underscore_must_use,
        reason = "TLS may already be torn down on thread exit"
    )]
    let _ = IN_PROFILER.try_with(|busy| {
        if busy.replace(true) {
            return;
        }
        if let Ok(mut guard) = BIG_ALLOCS.lock() {
            if let Some(map) = guard.as_mut() {
                map.remove(&(ptr as usize));
            }
        }
        busy.set(false);
    });
}

// SAFETY: Delegates all allocation operations directly to `mimalloc::MiMalloc` while
// maintaining lock-free counters and re-entrancy-guarded metadata for large allocations.
unsafe impl GlobalAlloc for Prof {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: Caller upholds `GlobalAlloc::alloc` invariants.
        let ptr = unsafe { mimalloc::MiMalloc.alloc(layout) };
        track(ptr, layout.size());
        ptr
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // SAFETY: Caller upholds `GlobalAlloc::alloc_zeroed` invariants.
        let ptr = unsafe { mimalloc::MiMalloc.alloc_zeroed(layout) };
        track(ptr, layout.size());
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        untrack(ptr, layout.size());
        // SAFETY: Caller upholds `GlobalAlloc::dealloc` invariants.
        unsafe { mimalloc::MiMalloc.dealloc(ptr, layout) };
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        untrack(ptr, layout.size());
        // SAFETY: Caller upholds `GlobalAlloc::realloc` invariants.
        let next = unsafe { mimalloc::MiMalloc.realloc(ptr, layout, new_size) };
        if !next.is_null() {
            track(next, new_size);
        }
        next
    }
}

/// Formats a snapshot of live Rust heap usage by size class and top large allocations.
#[allow(
    clippy::let_underscore_must_use,
    reason = "writing into a String via fmt::Write is infallible and TLS may be torn down"
)]
pub fn format_report() -> String {
    let mut out = String::from("Rust heap live summary (memprof):\n");
    let mut total_bytes: isize = 0;
    for (idx, (label, _)) in SIZE_CLASSES.iter().enumerate() {
        let bytes = LIVE_BYTES[idx].load(Ordering::Relaxed);
        let count = LIVE_COUNT[idx].load(Ordering::Relaxed);
        total_bytes = total_bytes.saturating_add(bytes);
        let _ = writeln!(
            out,
            "  {label:<10} {:>8.2} MiB ({count} live)",
            bytes as f64 / (1024.0 * 1024.0)
        );
    }
    let _ = writeln!(
        out,
        "  TOTAL      {:>8.2} MiB",
        total_bytes as f64 / (1024.0 * 1024.0)
    );

    let mut top: Vec<(usize, String)> = Vec::new();
    let _ = IN_PROFILER.try_with(|busy| {
        if busy.replace(true) {
            return;
        }
        if let Ok(guard) = BIG_ALLOCS.lock() {
            if let Some(map) = guard.as_ref() {
                top.extend(map.values().cloned());
            }
        }
        busy.set(false);
    });
    top.sort_by(|a, b| b.0.cmp(&a.0));
    if !top.is_empty() {
        let _ = writeln!(
            out,
            "Top live allocations >= 128 KiB ({} total):",
            top.len()
        );
        for (size, trace) in top.into_iter().take(10) {
            let first_line = trace.lines().next().unwrap_or("?");
            let _ = writeln!(
                out,
                "  {:>8.2} MiB  {first_line}",
                size as f64 / (1024.0 * 1024.0)
            );
        }
    }
    out
}

/// Starts a background logger when `ALOLITE_MEMPROF_SECS` is set to a positive integer.
pub fn spawn_periodic_logger() {
    let secs = std::env::var("ALOLITE_MEMPROF_SECS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .filter(|&s| s > 0);
    let Some(interval_secs) = secs else {
        return;
    };
    #[allow(
        clippy::let_underscore_must_use,
        reason = "best-effort developer profiler logger thread"
    )]
    let _ = std::thread::Builder::new()
        .name("alolite-memprof".into())
        .spawn(move || loop {
            std::thread::sleep(Duration::from_secs(interval_secs));
            alolite_common::logger::log_tag(
                "memprof",
                alolite_common::logger::LogLevel::Info,
                &format_report(),
            );
        });
}
