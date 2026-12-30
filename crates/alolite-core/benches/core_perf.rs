use std::hint::black_box;
use std::io::{self, Write};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use serde::Serialize;
use serde_json::json;

use alolite_common::data_dir::AppPaths;
use alolite_common::keyring_store::{InMemoryKeyringBackend, MasterKeyStore};
use alolite_protocol::messaging::{ChatMessage, MessageKind, Thread};
use alolite_protocol::param_cipher::ParamCipher;
use alolite_storage::{
    load_threads_cache, persist_threads, save_threads_cache, MessageStore, StoredMessage,
    StoredThread,
};

#[derive(Serialize)]
struct BenchStats {
    task: &'static str,
    dataset: String,
    iterations: usize,
    min_ms: f64,
    avg_ms: f64,
    p50_ms: f64,
    p95_ms: f64,
    p99_ms: f64,
    rss_mib: Option<f64>,
    pss_mib: Option<f64>,
}

#[derive(Serialize)]
struct BenchReport {
    os: &'static str,
    arch: &'static str,
    cpus: usize,
    results: Vec<BenchStats>,
}

fn round3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

fn percentile(sorted: &[f64], p: usize) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let idx = (sorted.len().saturating_sub(1) * p) / 100;
    sorted[idx]
}

fn read_proc_memory_mib() -> (Option<f64>, Option<f64>) {
    #[cfg(target_os = "linux")]
    {
        if let Ok(text) = std::fs::read_to_string("/proc/self/smaps_rollup") {
            let mut rss_kb: Option<f64> = None;
            let mut pss_kb: Option<f64> = None;
            for line in text.lines() {
                if let Some(rest) = line.strip_prefix("Rss:") {
                    rss_kb = rest
                        .split_whitespace()
                        .next()
                        .and_then(|v| v.parse::<f64>().ok());
                } else if let Some(rest) = line.strip_prefix("Pss:") {
                    pss_kb = rest
                        .split_whitespace()
                        .next()
                        .and_then(|v| v.parse::<f64>().ok());
                }
            }
            return (
                rss_kb.map(|kb| round3(kb / 1024.0)),
                pss_kb.map(|kb| round3(kb / 1024.0)),
            );
        }
    }
    (None, None)
}

fn measure<F>(
    task: &'static str,
    dataset: String,
    warmup: usize,
    iterations: usize,
    mut f: F,
) -> Result<BenchStats>
where
    F: FnMut(usize) -> Result<()>,
{
    for i in 0..warmup {
        f(i)?;
    }

    let mut samples_ms = Vec::with_capacity(iterations);
    for i in 0..iterations {
        let start = Instant::now();
        f(warmup + i)?;
        let elapsed = start.elapsed();
        samples_ms.push(elapsed.as_secs_f64() * 1000.0);
    }

    samples_ms.sort_by(f64::total_cmp);
    let sum: f64 = samples_ms.iter().sum();
    let count = samples_ms.len().max(1) as f64;
    let min_ms = samples_ms.first().copied().unwrap_or(0.0);
    let (rss_mib, pss_mib) = read_proc_memory_mib();

    Ok(BenchStats {
        task,
        dataset,
        iterations,
        min_ms: round3(min_ms),
        avg_ms: round3(sum / count),
        p50_ms: round3(percentile(&samples_ms, 50)),
        p95_ms: round3(percentile(&samples_ms, 95)),
        p99_ms: round3(percentile(&samples_ms, 99)),
        rss_mib,
        pss_mib,
    })
}

fn sample_chat_message(thread_idx: usize, msg_idx: usize, ts: i64) -> ChatMessage {
    let text = if msg_idx.is_multiple_of(500) {
        format!("Bao cao tong ket quy bon dac biet #{thread_idx}_{msg_idx}")
    } else {
        format!("Tin nhan trao doi cong viec hang ngay binh thuong #{thread_idx}_{msg_idx}")
    };
    ChatMessage {
        kind: MessageKind::Text,
        id: format!("m_{thread_idx}_{msg_idx}"),
        sender: if msg_idx.is_multiple_of(2) {
            "Nguyen Van A".to_string()
        } else {
            "Do Minh Quan".to_string()
        },
        sender_id: Some(format!("u_{}", msg_idx % 4)),
        text,
        time: "10:00".to_string(),
        is_outgoing: msg_idx.is_multiple_of(2),
        ts,
        ..ChatMessage::default()
    }
}

fn build_threads(thread_count: usize, msgs_per_thread: usize) -> Vec<Thread> {
    let base_ts = 1_700_000_000_000i64;
    (0..thread_count)
        .map(|t_idx| {
            let messages: Vec<ChatMessage> = (0..msgs_per_thread)
                .map(|m_idx| sample_chat_message(t_idx, m_idx, base_ts + (m_idx as i64) * 1000))
                .collect();
            let preview = messages.last().map(|m| m.text.clone()).unwrap_or_default();
            Thread {
                id: format!("thread_{t_idx}"),
                name: format!("Nhom du an #{t_idx}"),
                preview,
                time: "10:00".to_string(),
                is_group: t_idx.is_multiple_of(3),
                messages,
                ..Thread::default()
            }
        })
        .collect()
}

fn sample_stored_message(thread_id: &str, idx: usize, ts: i64) -> StoredMessage {
    let (sender_name, text) = if idx.is_multiple_of(100) {
        (
            "Do Minh Quan",
            "Bao cao tong ket quy bon dac biet quan trong",
        )
    } else {
        (
            "Nguyen Van A",
            "Tin nhan trao doi cong viec hang ngay bình thường",
        )
    };
    StoredMessage {
        msg_id: format!("msg_{thread_id}_{idx}"),
        thread_id: thread_id.to_string(),
        sender_id: format!("sender_{}", idx % 5),
        sender_name: sender_name.to_string(),
        text: format!("{text} #{idx}"),
        msg_type: "chat.text".to_string(),
        ts,
        is_outgoing: idx.is_multiple_of(2),
        raw_json: json!({"msgId": format!("msg_{thread_id}_{idx}"), "ts": ts}).to_string(),
        is_recalled: false,
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "Benchmark runner orchestrates all core performance scenarios sequentially"
)]
fn run_suite(
    quick: bool,
    task_filter: Option<&str>,
    iters_override: Option<usize>,
) -> Result<BenchReport> {
    let dir = tempfile::tempdir()?;
    let paths = AppPaths::new(dir.path());
    let key_store = MasterKeyStore::with_backend(Arc::new(InMemoryKeyringBackend::default()));
    let db_path = dir.path().join("bench_history.db");

    let wants = |name: &str| -> bool { task_filter.is_none_or(|pat| name.contains(pat)) };
    let resolve_iters = |default_iters: usize| -> usize { iters_override.unwrap_or(default_iters) };

    let thread_count = if quick { 60 } else { 200 };
    let msgs_per_thread = 20usize;
    let history_rows = if quick { 4_000 } else { 20_000 };
    let bulk_threads = build_threads(thread_count, msgs_per_thread);

    let needs_heavy_db = wants("sqlite_sqlcipher_cold_open")
        || wants("sqlite_history_pagination_50")
        || wants("sqlite_fts5_search");
    let needs_any_db = needs_heavy_db || wants("sqlite_persist_threads");

    if needs_any_db {
        let mut store = MessageStore::open_with_keyring(&db_path, &key_store)?;
        persist_threads(&mut store, &bulk_threads)?;
        if needs_heavy_db {
            store.upsert_thread(&StoredThread {
                thread_id: "t_heavy".to_string(),
                name: "Heavy History Thread".to_string(),
                is_group: true,
                last_ts: 1_700_000_000_000 + (history_rows as i64) * 100,
            })?;
            for i in 0..history_rows {
                let msg = sample_stored_message("t_heavy", i, 1_700_000_000_000 + (i as i64) * 100);
                store.upsert_message(&msg)?;
            }
        }
    }

    let mut results = Vec::new();

    if wants("sqlite_sqlcipher_cold_open") {
        results.push(measure(
            "sqlite_sqlcipher_cold_open",
            format!("{thread_count}t_{history_rows}m"),
            2,
            resolve_iters(10),
            |_| {
                let opened = MessageStore::open_with_keyring(&db_path, &key_store)?;
                let threads = opened.all_threads()?;
                black_box(threads.len());
                Ok(())
            },
        )?);
    }

    if wants("sqlite_history_pagination_50") || wants("sqlite_fts5_search") {
        let store = MessageStore::open_with_keyring(&db_path, &key_store)?;

        if wants("sqlite_history_pagination_50") {
            results.push(measure(
                "sqlite_history_pagination_50",
                format!("{history_rows}m_page50"),
                5,
                resolve_iters(50),
                |_| {
                    let page1 = store.messages_page("t_heavy", None, 50)?;
                    let page2 = store.messages_page("t_heavy", page1.next_cursor.as_ref(), 50)?;
                    black_box(page2.messages.len());
                    Ok(())
                },
            )?);
        }

        if wants("sqlite_fts5_search") {
            results.push(measure(
                "sqlite_fts5_search",
                format!("{history_rows}m_limit50"),
                5,
                resolve_iters(30),
                |_| {
                    let hits = store.search_messages("tong ket quy bon dac biet", 50)?;
                    black_box(hits.len());
                    Ok(())
                },
            )?);
        }
    }

    if wants("sqlite_persist_threads") {
        results.push(measure(
            "sqlite_persist_threads",
            format!("{thread_count}t_x_{msgs_per_thread}m"),
            1,
            resolve_iters(5),
            |_| {
                let mut s = MessageStore::open_with_keyring(&db_path, &key_store)?;
                let written = persist_threads(&mut s, &bulk_threads)?;
                black_box(written);
                Ok(())
            },
        )?);
    }

    if wants("sqlite_upsert_messages_unbatched") {
        let upsert_count = if quick { 200 } else { 1_000 };
        results.push(measure(
            "sqlite_upsert_messages_unbatched",
            format!("{upsert_count}m"),
            1,
            resolve_iters(5),
            |iter| {
                let mut s = MessageStore::open_with_keyring(&db_path, &key_store)?;
                let base = 1_800_000_000_000i64 + (iter as i64) * 100_000;
                for j in 0..upsert_count {
                    let msg =
                        sample_stored_message("t_upsert", iter * upsert_count + j, base + j as i64);
                    let inserted = s.upsert_message(&msg)?;
                    black_box(inserted);
                }
                Ok(())
            },
        )?);
    }

    if wants("sqlite_upsert_messages_batch") {
        let upsert_count = if quick { 200 } else { 1_000 };
        results.push(measure(
            "sqlite_upsert_messages_batch",
            format!("{upsert_count}m"),
            1,
            resolve_iters(5),
            |iter| {
                let mut s = MessageStore::open_with_keyring(&db_path, &key_store)?;
                let base = 1_800_000_000_000i64 + (iter as i64) * 100_000;
                let batch: Vec<StoredMessage> = (0..upsert_count)
                    .map(|j| {
                        sample_stored_message(
                            "t_upsert_batch",
                            iter * upsert_count + j,
                            base + j as i64,
                        )
                    })
                    .collect();
                let inserted = s.upsert_messages_batch(&batch)?;
                black_box(inserted);
                Ok(())
            },
        )?);
    }

    let active_uin = "bench_uin";
    if wants("threads_cache_save") {
        results.push(measure(
            "threads_cache_save",
            format!("{thread_count}t_x_{msgs_per_thread}m"),
            2,
            resolve_iters(15),
            |_| {
                save_threads_cache(&paths, active_uin, &bulk_threads);
                Ok(())
            },
        )?);
    }

    if wants("threads_cache_load") {
        if !wants("threads_cache_save") {
            save_threads_cache(&paths, active_uin, &bulk_threads);
        }
        results.push(measure(
            "threads_cache_load",
            format!("{thread_count}t_x_{msgs_per_thread}m"),
            2,
            resolve_iters(20),
            |_| {
                let loaded = load_threads_cache(&paths, active_uin);
                black_box(loaded.len());
                Ok(())
            },
        )?);
    }

    if wants("param_cipher_build_body_x100") {
        let cipher = ParamCipher::new("30", "bench-imei-0001", 1_700_000_000)?;
        let payload = json!({
            "toid": "1234567890",
            "msg": "Bench payload for ParamCipher v2 signkey and AES encryption",
            "clientId": 1700000000123i64,
            "imei": "bench-imei-0001"
        });
        results.push(measure(
            "param_cipher_build_body_x100",
            "100_calls".to_string(),
            5,
            resolve_iters(30),
            |_| {
                for _ in 0..100 {
                    let body = cipher.build_body("30", "694", &payload, "chat")?;
                    black_box(body);
                }
                Ok(())
            },
        )?);
    }

    let cpus = std::thread::available_parallelism()
        .map(usize::from)
        .unwrap_or(1);

    Ok(BenchReport {
        os: std::env::consts::OS,
        arch: std::env::consts::ARCH,
        cpus,
        results,
    })
}

fn print_table(report: &BenchReport) -> io::Result<()> {
    let mut out = io::stdout().lock();
    writeln!(
        out,
        "Hardware/OS: os={} arch={} cpus={}",
        report.os, report.arch, report.cpus
    )?;
    writeln!(
        out,
        "{:<34} {:<14} {:>5} {:>9} {:>9} {:>9} {:>9} {:>9} {:>8}",
        "task", "dataset", "iters", "min_ms", "avg_ms", "p50_ms", "p95_ms", "p99_ms", "pss_mib"
    )?;
    for r in &report.results {
        let pss = r
            .pss_mib
            .map(|v| format!("{v:.1}"))
            .unwrap_or_else(|| "-".to_string());
        writeln!(
            out,
            "{:<34} {:<14} {:>5} {:>9.3} {:>9.3} {:>9.3} {:>9.3} {:>9.3} {:>8}",
            r.task, r.dataset, r.iterations, r.min_ms, r.avg_ms, r.p50_ms, r.p95_ms, r.p99_ms, pss
        )?;
    }
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let json_mode = args.iter().any(|a| a == "--json")
        || std::env::var("ALOLITE_BENCH_FORMAT").is_ok_and(|v| v.eq_ignore_ascii_case("json"));
    let quick = args.iter().any(|a| a == "--quick");
    let mut task_filter: Option<String> = None;
    let mut iters_override: Option<usize> = None;
    let mut i = 1usize;
    while i < args.len() {
        if args[i] == "--task" {
            if let Some(v) = args.get(i + 1) {
                task_filter = Some(v.clone());
                i += 1;
            }
        } else if args[i] == "--iters" {
            if let Some(v) = args.get(i + 1) {
                if let Ok(n) = v.parse::<usize>() {
                    iters_override = Some(n.max(1));
                }
                i += 1;
            }
        }
        i += 1;
    }

    // Measure wall clock across setup + benchmarks to surface harness runtime clearly.
    let started = Instant::now();
    let report = run_suite(quick, task_filter.as_deref(), iters_override)?;
    let total: Duration = started.elapsed();

    if json_mode {
        let mut out = io::stdout().lock();
        writeln!(out, "{}", serde_json::to_string_pretty(&report)?)?;
    } else {
        print_table(&report)?;
        writeln!(
            io::stdout().lock(),
            "Total suite elapsed: {:.2}s",
            total.as_secs_f64()
        )?;
    }
    Ok(())
}
