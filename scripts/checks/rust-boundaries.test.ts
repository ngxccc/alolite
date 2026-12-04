import { afterEach, describe, expect, it } from "bun:test";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import {
  checkAppPathsBoundary,
  checkDropCallErrorSwallowing,
  checkStoreHandleBoundary,
  checkTauriCommandBlockingReads,
  evaluateRustLineRules,
} from "./rust-boundaries.ts";

const tempRepos: string[] = [];

afterEach(() => {
  while (tempRepos.length > 0) {
    const dir = tempRepos.pop();
    if (dir) rmSync(dir, { recursive: true, force: true });
  }
});

describe("rust boundary guardrails", () => {
  it("checks StoreHandle boundaries in core/engine, bin/alolite-mcp.rs, and alolite-desktop/src while exempting store_handle.rs and tests.rs", () => {
    const fakeRepo = mkdtempSync(path.join(tmpdir(), "alolite-arch-"));
    tempRepos.push(fakeRepo);
    mkdirSync(path.join(fakeRepo, "crates/alolite-core/src/core/engine"), { recursive: true });
    mkdirSync(path.join(fakeRepo, "crates/alolite-core/src/bin"), { recursive: true });
    mkdirSync(path.join(fakeRepo, "crates/alolite-desktop/src"), { recursive: true });

    writeFileSync(
      path.join(fakeRepo, "crates/alolite-core/src/core/engine/threads.rs"),
      "let _ = MessageStore::open(&db);\n",
    );
    writeFileSync(
      path.join(fakeRepo, "crates/alolite-core/src/core/engine/store_handle.rs"),
      "let _ = MessageStore::open(&db);\n",
    );
    writeFileSync(
      path.join(fakeRepo, "crates/alolite-core/src/core/engine/tests.rs"),
      "let _ = MessageStore::open(&db);\n",
    );
    writeFileSync(
      path.join(fakeRepo, "crates/alolite-core/src/bin/alolite-mcp.rs"),
      "let _ = alolite_core::storage::db_path_for_account(&uin);\n",
    );
    writeFileSync(
      path.join(fakeRepo, "crates/alolite-desktop/src/commands.rs"),
      "let _ = MessageStore::open(&db);\n",
    );
    writeFileSync(
      path.join(fakeRepo, "crates/alolite-desktop/src/main.rs"),
      [
        "use alolite_core::{data_dir, logger, storage, CoreEngine};",
        "let _ = storage::load_threads_cache(&paths, uin);",
        "storage::load_history_into_threads(&db, &mut threads, 50);",
      ].join("\n"),
    );

    const hits = checkStoreHandleBoundary(fakeRepo);
    expect(hits.map((h) => h.location)).toEqual([
      "crates/alolite-core/src/core/engine/threads.rs:1",
      "crates/alolite-core/src/bin/alolite-mcp.rs:1",
      "crates/alolite-core/src/bin/alolite-mcp.rs:1",
      "crates/alolite-desktop/src/commands.rs:1",
      "crates/alolite-desktop/src/main.rs:1",
      "crates/alolite-desktop/src/main.rs:2",
      "crates/alolite-desktop/src/main.rs:3",
    ]);
  });

  it("catches historical StoreHandle bypasses while ignoring comments and #[cfg(test)]", () => {
    const sample = [
      "// db_path_for_account in comment is fine",
      "let db = db_path_for_account(&uin);",
      "let _ = MessageStore::open(&db);",
      "#[cfg(test)]",
      "mod tests {",
      '  let _ = MessageStore::open(":memory:");',
      "}",
    ].join("\n");

    const hits = evaluateRustLineRules("store-handle-boundary", "threads.rs", sample, [
      { pattern: "db_path_for_account", message: "use StoreHandle" },
      { pattern: "MessageStore::open", message: "use StoreHandle" },
    ]);

    expect(hits.length).toBe(2);
    expect(hits[0]?.location).toBe("threads.rs:2");
    expect(hits[1]?.location).toBe("threads.rs:3");
  });

  it("catches protocol/storage boundary leaks and ignores doc comments", () => {
    const protoSample = [
      "//! Keeps protocol/ free of rusqlite",
      "use rusqlite::Connection;",
      "use crate::storage::MessageStore;",
    ].join("\n");

    const protoHits = evaluateRustLineRules(
      "protocol-storage-purity",
      "protocol/sync/mod.rs",
      protoSample,
      [
        { pattern: "rusqlite", message: "no rusqlite" },
        { pattern: "crate::storage", message: "no storage" },
      ],
    );
    expect(protoHits.length).toBe(2);

    const storageHits = evaluateRustLineRules(
      "protocol-storage-purity",
      "storage/sync_ingest.rs",
      "use crate::protocol::session::Session;",
      [{ pattern: "crate::protocol::session", message: "no session" }],
    );
    expect(storageHits.length).toBe(1);
  });

  it("catches blocking autoreply/file reads and writes across all alolite-desktop/src files", () => {
    const hits = evaluateRustLineRules(
      "tauri-command-blocking-read",
      "commands.rs",
      "pub fn get_autoreply_rules() -> Result<Vec<AutoReplyRule>, String> { Ok(load_autoreply_rules()) }",
      [{ pattern: "load_autoreply_rules", message: "use CoreEngine cache" }],
    );
    expect(hits.length).toBe(1);

    const fakeRepo = mkdtempSync(path.join(tmpdir(), "alolite-desktop-io-"));
    tempRepos.push(fakeRepo);
    mkdirSync(path.join(fakeRepo, "crates/alolite-desktop/src"), { recursive: true });
    writeFileSync(
      path.join(fakeRepo, "crates/alolite-desktop/src/main.rs"),
      [
        "session.load_or_init_device_identity(paths.device_file());",
        "let _ = session.load_from_file(paths.session_file());",
        "let _ = AppSettings::load(paths.settings_file());",
      ].join("\n"),
    );
    writeFileSync(
      path.join(fakeRepo, "crates/alolite-desktop/src/commands.rs"),
      [
        "let _ = alolite_core::core::stickers::export_custom_stickers_template(&dest);",
        "let _ = std::fs::create_dir_all(&p);",
        'let _ = std::fs::write(&p, b"x");',
        "let _ = state.engine.export_custom_stickers_template().await;",
      ].join("\n"),
    );

    const desktopHits = checkTauriCommandBlockingReads(fakeRepo);
    expect(desktopHits.map((h) => h.location)).toEqual([
      "crates/alolite-desktop/src/commands.rs:1",
      "crates/alolite-desktop/src/commands.rs:2",
      "crates/alolite-desktop/src/commands.rs:3",
      "crates/alolite-desktop/src/main.rs:1",
      "crates/alolite-desktop/src/main.rs:2",
      "crates/alolite-desktop/src/main.rs:3",
    ]);
  });

  it("bans set_current_dir everywhere and raw relative storage literals outside data_dir.rs and test modules", () => {
    const fakeRepo = mkdtempSync(path.join(tmpdir(), "alolite-app-paths-"));
    tempRepos.push(fakeRepo);
    mkdirSync(path.join(fakeRepo, "crates/alolite-core/src/common"), { recursive: true });
    mkdirSync(path.join(fakeRepo, "crates/alolite-core/src/core/engine"), { recursive: true });
    mkdirSync(path.join(fakeRepo, "crates/alolite-core/src/storage"), { recursive: true });
    mkdirSync(path.join(fakeRepo, "crates/alolite-core/src/protocol/session"), { recursive: true });
    mkdirSync(path.join(fakeRepo, "crates/alolite-desktop/src"), { recursive: true });

    writeFileSync(
      path.join(fakeRepo, "crates/alolite-core/src/common/data_dir.rs"),
      [
        'pub const SESSION_FILE: &str = "session.json";',
        'pub fn bad() { let _ = std::env::set_current_dir("/tmp"); }',
        "#[cfg(test)]",
        "mod tests {",
        '  fn ok_test() { let _ = std::env::set_current_dir("/tmp"); }',
        "}",
      ].join("\n"),
    );
    writeFileSync(
      path.join(fakeRepo, "crates/alolite-core/src/storage/thread_cache.rs"),
      [
        '// "session.json" in comment is ignored',
        'let _ = std::fs::read_to_string("session.json");',
        'let _ = std::fs::read_to_string("threads_cache.json");',
        'let _ = std::fs::create_dir_all("accounts");',
      ].join("\n"),
    );
    writeFileSync(
      path.join(fakeRepo, "crates/alolite-core/src/protocol/session/transport.rs"),
      [
        'let _ = std::path::Path::new("dump");',
        'let _ = std::fs::create_dir_all("stickers_cache");',
        'let _ = std::fs::write("stickers_cache/k.png", b"");',
      ].join("\n"),
    );
    writeFileSync(
      path.join(fakeRepo, "crates/alolite-desktop/src/commands.rs"),
      [
        'let _ = std::fs::write("custom_stickers.json", "{}");',
        'let _ = std::fs::write("alolite.log", "");',
        'let _ = std::fs::write("alolite.log.1", "");',
        'eprintln!("! nạp session.json thất bại");',
      ].join("\n"),
    );
    writeFileSync(
      path.join(fakeRepo, "crates/alolite-core/src/core/engine/tests.rs"),
      'let _ = std::fs::read_to_string("zalo_history.db");\n',
    );

    const hits = checkAppPathsBoundary(fakeRepo);
    expect(hits.map((h) => h.location)).toEqual([
      "crates/alolite-core/src/common/data_dir.rs:2",
      "crates/alolite-core/src/protocol/session/transport.rs:1",
      "crates/alolite-core/src/protocol/session/transport.rs:2",
      "crates/alolite-core/src/protocol/session/transport.rs:3",
      "crates/alolite-core/src/storage/thread_cache.rs:2",
      "crates/alolite-core/src/storage/thread_cache.rs:3",
      "crates/alolite-core/src/storage/thread_cache.rs:4",
      "crates/alolite-desktop/src/commands.rs:1",
      "crates/alolite-desktop/src/commands.rs:2",
      "crates/alolite-desktop/src/commands.rs:3",
    ]);
  });

  it("checkCoreEngineAsyncBlockingFs flags std::fs:: in async fn outside spawn_blocking", () => {
    const fakeRepo = mkdtempSync(path.join(tmpdir(), "alolite-async-fs-"));
    tempRepos.push(fakeRepo);
    mkdirSync(path.join(fakeRepo, "crates/alolite-core/src/core/engine"), { recursive: true });
    writeFileSync(
      path.join(fakeRepo, "crates/alolite-core/src/core/engine/sample.rs"),
      [
        "pub async fn bad(p: std::path::PathBuf) {",
        "  let _ = std::fs::remove_file(&p);",
        "  tokio::task::spawn_blocking(move || {",
        "    let _ = std::fs::remove_file(&p);",
        "  }).await;",
        "}",
      ].join("\n"),
    );
    const { checkCoreEngineAsyncBlockingFs } = require("./rust-boundaries.ts");
    const hits = checkCoreEngineAsyncBlockingFs(fakeRepo);
    expect(hits.map((h: { location: string }) => h.location)).toEqual([
      "crates/alolite-core/src/core/engine/sample.rs:2",
    ]);
  });

  it("checkDropCallErrorSwallowing flags drop(<call>) while allowing guard/take drops and #[cfg(test)]", () => {
    const fakeRepo = mkdtempSync(path.join(tmpdir(), "alolite-drop-call-"));
    tempRepos.push(fakeRepo);
    mkdirSync(path.join(fakeRepo, "crates/alolite-core/src"), { recursive: true });
    mkdirSync(path.join(fakeRepo, "crates/alolite-desktop/src"), { recursive: true });
    writeFileSync(
      path.join(fakeRepo, "crates/alolite-core/src/sample.rs"),
      [
        "fn ok_drops(guard: MutexGuard<()>, mut file: Option<File>) {",
        "  drop(guard);",
        "  drop(file.take());",
        "}",
        "fn bad_drops() {",
        "  drop(std::fs::remove_file(&p));",
        "  drop(",
        "    tokio::task::spawn_blocking(move || {}).await",
        "  );",
        "}",
        "#[cfg(test)]",
        "mod tests {",
        "  fn test_ok() { drop(std::fs::remove_file(&p)); }",
        "}",
      ].join("\n"),
    );
    writeFileSync(
      path.join(fakeRepo, "crates/alolite-desktop/src/win.rs"),
      "fn show() { drop(win.show()); }\n",
    );

    const hits = checkDropCallErrorSwallowing(fakeRepo);
    expect(hits.map((h) => h.location)).toEqual([
      "crates/alolite-core/src/sample.rs:6",
      "crates/alolite-core/src/sample.rs:7",
      "crates/alolite-desktop/src/win.rs:1",
    ]);
  });
});
