# Tracy Profiler (Optional)

AloLite includes an optional `tracy` Cargo feature for real-time profiling with [Tracy](https://github.com/wolfpld/tracy). It is **disabled by default** and adds zero overhead to standard builds.

## Where it lives

- `crates/alolite-desktop/Cargo.toml`: `tracy = ["dep:tracing", "dep:tracing-subscriber", "dep:tracing-tracy", "alolite-call-media/tracy"]`
- `crates/alolite-desktop/src/tracy_prof.rs`: `init()`, `enter_span(name)`, `mark_event(name)` (with unit tests)
- `crates/alolite-desktop/src/main.rs`: calls `tracy_prof::init()` at startup under `#[cfg(feature = "tracy")]`
- `crates/alolite-call-media/src/engine/rtp.rs`: `call.decode_and_queue_audio` span
- `crates/alolite-storage/src/messages.rs`: `db.upsert_messages_batch` span (enabled when `alolite-storage/tracy` is turned on)

## Running

```bash
# Release build with Tracy enabled (recommended for lag/spike profiling)
cargo run --release -p alolite-desktop --features tracy
```

## Protocol compatibility

`tracing-tracy 0.11.4` pulls `tracy-client-sys 0.29.0`, which uses **`ProtocolVersion = 82`** — compatible with **Tracy `v0.14.0` / `v0.14.1`** (`tracy-capture` / `tracy-csvexport`). Tracy `0.15.0` is incompatible until a newer `tracy-client-sys` release is published.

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
