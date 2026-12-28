# Tracy Profiler (Optional)

AloLite includes an optional `tracy` Cargo feature for real-time profiling with [Tracy](https://github.com/wolfpld/tracy). It is **disabled by default** and adds zero overhead to standard builds.

## Where it lives

- `crates/alolite-desktop/Cargo.toml`: `tracy = ["dep:tracing", "dep:tracing-subscriber", "dep:tracing-tracy", "alolite-call-media/tracy", "alolite-core/tracy"]`
- `crates/alolite-core/Cargo.toml`: `tracy = ["alolite-storage/tracy"]`
- `crates/alolite-desktop/src/tracy_prof.rs`: `init()` (with idempotency unit test)
- `crates/alolite-desktop/src/main.rs`: calls `tracy_prof::init()` after CLI/MCP early exits and logging initialization under `#[cfg(feature = "tracy")]`
- `crates/alolite-call-media/src/engine/rtp.rs`: `call.decode_and_queue_audio` span
- `crates/alolite-call-media/src/video/mod.rs`: `video.reassembler_push` span
- `crates/alolite-storage/src/messages.rs`: `db.upsert_messages_batch` and `db.batch_upsert_threads_and_messages` spans

## Running

```bash
# Release build with Tracy enabled (recommended for lag/spike profiling)
cargo run --release -p alolite-desktop --features tracy
```

## Protocol compatibility

`tracing-tracy 0.12.0` pulls `tracy-client 0.19.1` and `tracy-client-sys 0.31.0`, which targets **Tracy `v0.15.0`** (`tracy-capture` / `tracy-csvexport`).

## Capturing & exporting (CLI)

If `tracy-capture` and `tracy-csvexport` are installed:

```bash
tracy-capture -o /tmp/alolite.tracy &
cargo run --release -p alolite-desktop --features tracy
tracy-csvexport /tmp/alolite.tracy > /tmp/alolite-tracy.csv
```

## Verification

```bash
cargo test -p alolite-desktop --features tracy tracy_prof::tests
cargo check -p alolite-desktop --features tracy
```

## Desktop Benchmark Script

Use `scripts/bench-desktop.sh` on Linux to record cold-start, idle CPU%, and RSS/PSS metrics on release builds and emit a Markdown table:

```bash
./scripts/bench-desktop.sh --warmup 30 --sample 5
./scripts/bench-desktop.sh --bin target/release/alolite-desktop --warmup 10 --sample 5
```

The script launches the binary with `ALOLITE_BENCH=1` so startup timing markers (`bench:first_ui_ms`, `bench:first_messages_load_ms`) are only logged during benchmark runs.
