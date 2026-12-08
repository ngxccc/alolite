import { afterEach, describe, expect, it } from "bun:test";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import {
  checkAppPathsBoundary,
  checkCoreEngineAsyncBlockingFs,
  checkDropCallErrorSwallowing,
  checkEventSinkNoDirectWindowQueries,
  checkNoDesktopInCore,
  checkNoUnpooledStoreOpen,
  checkStoreHandleBoundary,
  checkTauriCommandBlockingReads,
  evaluateAppPathsRules,
  evaluateCoreAsyncBlockingFs,
  evaluateDropCallSwallowing,
  evaluateRustLineRules,
  evaluateNoFromErrorInDispatch,
  evaluateNoMixedRustTypesOrConstantsInLogic,
  evaluateNoStringErrorClassification,
  evaluateTypedTauriCommandErrors,
  evaluateVietnameseInErrorConstructors,
  evaluateZaloHostsInEndpointsOnly,
} from "./rust-boundaries.ts";
import { stripCfgTestItems } from "./shared.ts";

const tempRepos: string[] = [];

afterEach(() => {
  while (tempRepos.length > 0) {
    const dir = tempRepos.pop();
    if (dir) rmSync(dir, { recursive: true, force: true });
  }
});

describe("rust boundary guardrails", () => {
  it("checks StoreHandle boundaries in core/engine, bin/alolite-mcp.rs, and alolite-desktop/src while exempting store_handle/ and tests.rs", () => {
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
    mkdirSync(path.join(fakeRepo, "crates/alolite-core/src/core/engine/store_handle"), {
      recursive: true,
    });
    writeFileSync(
      path.join(fakeRepo, "crates/alolite-core/src/core/engine/store_handle/sync.rs"),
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
    const hits = checkCoreEngineAsyncBlockingFs(fakeRepo);
    expect(hits.map((h) => h.location)).toEqual([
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

  it("scans production code after inline #[cfg(test)] mod, fn, use, static, field, and block items with exact line numbers", () => {
    const sample = [
      "#[cfg(test)]", // 1
      "mod tests;", // 2
      "#[cfg(test)]", // 3
      "use crate::storage::{MessageStore, db_path_for_account};", // 4
      "#[cfg(test)]", // 5
      '#[allow(clippy::expect_used, reason = "unit test helper")]', // 6
      "mod inline_tests {", // 7
      '  const TRICKY: &str = "} not end of block";', // 8
      '  const RAW: &str = r#"} still not end"#;', // 9
      "  const CH: char = '}';", // 10
      "  /* nested /* } */ comment */", // 11
      "  fn helper() {", // 12
      '    let _ = MessageStore::open(":memory:");', // 13
      "  }", // 14
      "}", // 15
      "#[cfg(test)]", // 16
      "pub(super) fn test_only_fn<A, B>(a: A, b: B) {", // 17
      '  let _ = MessageStore::open(":memory:");', // 18
      "}", // 19
      "pub struct Holder {", // 20
      "  #[cfg(test)]", // 21
      "  #[serde(skip)]", // 22
      "  pub(crate) skip_builtin: bool,", // 23
      "  pub live: bool,", // 24
      "}", // 25
      "pub fn prod_after_tests(uin: &str) {", // 26
      "  #[cfg(test)]", // 27
      "  {", // 28
      '    let _ = MessageStore::open(":memory:");', // 29
      "  }", // 30
      "  let db = db_path_for_account(uin);", // 31
      "  let _ = MessageStore::open(&db);", // 32
      "}", // 33
    ].join("\n");

    const stripped = stripCfgTestItems(sample);
    expect(stripped.split("\n").length).toBe(sample.split("\n").length);

    const hits = evaluateRustLineRules("store-handle-boundary", "engine/mod.rs", sample, [
      { pattern: "db_path_for_account", message: "use StoreHandle" },
      { pattern: "MessageStore::open", message: "use StoreHandle" },
    ]);
    expect(hits.map((h) => h.location)).toEqual(["engine/mod.rs:31", "engine/mod.rs:32"]);
  });

  it("scans production code after #[cfg(test)] items across AppPaths, async blocking fs, and drop-call scanners", () => {
    const appPathsSample = [
      "#[cfg(test)]", // 1
      "mod tests {", // 2
      '  fn ok() { let _ = std::fs::read_to_string("session.json"); }', // 3
      "}", // 4
      "pub fn prod() {", // 5
      '  let _ = std::fs::read_to_string("session.json");', // 6
      "}", // 7
    ].join("\n");
    expect(
      evaluateAppPathsRules("common/keyring_store.rs", appPathsSample, false).map(
        (h) => h.location,
      ),
    ).toEqual(["common/keyring_store.rs:6"]);

    const asyncFsSample = [
      "impl Engine {", // 1
      "  #[cfg(test)]", // 2
      "  pub(super) async fn test_helper(p: &std::path::Path) {", // 3
      "    let _ = std::fs::remove_file(p);", // 4
      "  }", // 5
      "  pub async fn prod_handler(p: &std::path::Path) {", // 6
      "    let _ = std::fs::remove_file(p);", // 7
      "  }", // 8
      "}", // 9
    ].join("\n");
    expect(
      evaluateCoreAsyncBlockingFs("core/engine/background.rs", asyncFsSample).map(
        (h) => h.location,
      ),
    ).toEqual(["core/engine/background.rs:7"]);

    const dropSample = [
      "#[cfg(test)]", // 1
      "mod tests;", // 2
      "#[cfg(test)]", // 3
      "fn test_cleanup() {", // 4
      "  drop(std::fs::remove_file(&p));", // 5
      "}", // 6
      "pub fn prod_cleanup() {", // 7
      "  drop(std::fs::remove_file(&p));", // 8
      "}", // 9
    ].join("\n");
    expect(
      evaluateDropCallSwallowing("core/engine/mod.rs", dropSample).map((h) => h.location),
    ).toEqual(["core/engine/mod.rs:8"]);
  });

  it("does not treat #[cfg(test)] inside comments or string literals as a test-item mask", () => {
    const sample = [
      "// #[cfg(test)] in a comment must not mask production code", // 1
      'const DOC: &str = "#[cfg(test)]";', // 2
      "let _ = MessageStore::open(&db);", // 3
    ].join("\n");

    const hits = evaluateRustLineRules("store-handle-boundary", "engine/mod.rs", sample, [
      { pattern: "MessageStore::open", message: "use StoreHandle" },
    ]);
    expect(hits.map((h) => h.location)).toEqual(["engine/mod.rs:3"]);
  });

  it("checkNoUnpooledStoreOpen bans MessageStore::open and open_with_keyring outside storage/ and tests", () => {
    const fakeRepo = mkdtempSync(path.join(tmpdir(), "alolite-no-unpooled-open-"));
    tempRepos.push(fakeRepo);
    mkdirSync(path.join(fakeRepo, "crates/alolite-core/src/core/engine"), { recursive: true });
    mkdirSync(path.join(fakeRepo, "crates/alolite-core/src/storage"), { recursive: true });
    mkdirSync(path.join(fakeRepo, "crates/alolite-desktop/src"), { recursive: true });

    writeFileSync(
      path.join(fakeRepo, "crates/alolite-core/src/core/engine/store_handle.rs"),
      [
        "// MessageStore::open(&p) in comment is ignored",
        "let _ = MessageStore::open(&p);",
        "let _ = MessageStore::open_with_keyring(&p, &ks);",
        "#[cfg(test)]",
        "mod tests {",
        '  let _ = MessageStore::open(":memory:");',
        "}",
      ].join("\n"),
    );
    writeFileSync(
      path.join(fakeRepo, "crates/alolite-core/src/core/engine/tests.rs"),
      "let _ = MessageStore::open(&p);\n",
    );
    writeFileSync(
      path.join(fakeRepo, "crates/alolite-core/src/storage/pool.rs"),
      "let _ = MessageStore::open_with_keyring(&p, &ks);\n",
    );
    writeFileSync(
      path.join(fakeRepo, "crates/alolite-desktop/src/commands.rs"),
      "let _ = MessageStore::open_with_keyring(&p, &ks);\n",
    );

    const hits = checkNoUnpooledStoreOpen(fakeRepo);
    expect(hits.map((h) => ({ rule: h.rule, location: h.location }))).toEqual([
      {
        rule: "no-unpooled-store-open",
        location: "crates/alolite-core/src/core/engine/store_handle.rs:2",
      },
      {
        rule: "no-unpooled-store-open",
        location: "crates/alolite-core/src/core/engine/store_handle.rs:3",
      },
      {
        rule: "no-unpooled-store-open",
        location: "crates/alolite-desktop/src/commands.rs:1",
      },
    ]);
  });

  it("checkNoDesktopInCore bans desktop_*.rs files and pub mod desktop_* in alolite-core/src", () => {
    const fakeRepo = mkdtempSync(path.join(tmpdir(), "alolite-no-desktop-core-"));
    tempRepos.push(fakeRepo);
    mkdirSync(path.join(fakeRepo, "crates/alolite-core/src/core"), { recursive: true });
    mkdirSync(path.join(fakeRepo, "crates/alolite-desktop/src/state"), { recursive: true });

    writeFileSync(
      path.join(fakeRepo, "crates/alolite-core/src/core/desktop_tray.rs"),
      "pub struct UnreadBadgeTracker;\n",
    );
    writeFileSync(
      path.join(fakeRepo, "crates/alolite-core/src/core/mod.rs"),
      [
        "// pub mod desktop_tray; in comment is ignored",
        "pub mod desktop_tray;",
        "pub(crate) mod desktop_notifications;",
        "pub mod engine;",
        "#[cfg(test)]",
        "mod tests {",
        "  pub mod desktop_helper {}",
        "}",
      ].join("\n"),
    );
    writeFileSync(
      path.join(fakeRepo, "crates/alolite-desktop/src/state/desktop_tray.rs"),
      "pub mod desktop_ok {}\n",
    );

    const hits = checkNoDesktopInCore(fakeRepo);
    expect(hits.map((h) => ({ rule: h.rule, location: h.location }))).toEqual([
      {
        rule: "no-desktop-in-core",
        location: "crates/alolite-core/src/core/desktop_tray.rs",
      },
      {
        rule: "no-desktop-in-core",
        location: "crates/alolite-core/src/core/mod.rs:2",
      },
      {
        rule: "no-desktop-in-core",
        location: "crates/alolite-core/src/core/mod.rs:3",
      },
    ]);
  });

  it("checkEventSinkNoDirectWindowQueries flags window/menu calls inside handle_core_event and CoreEventSink::emit", () => {
    const fakeRepo = mkdtempSync(path.join(tmpdir(), "alolite-event-sink-window-"));
    tempRepos.push(fakeRepo);
    mkdirSync(path.join(fakeRepo, "crates/alolite-desktop/src"), { recursive: true });

    writeFileSync(
      path.join(fakeRepo, "crates/alolite-desktop/src/notifications.rs"),
      [
        "impl NotificationController {",
        "  pub fn handle_core_event(&self, event: &CoreEvent) {",
        "    // win.is_focused() in comment is ignored",
        "    let _ = win.is_focused();",
        "    let _ = win.is_visible();",
        "    let _ = win.is_minimized();",
        "  }",
        "  fn query_window_focus(&self) {",
        "    let _ = win.is_focused();",
        "  }",
        "}",
        "#[cfg(test)]",
        "mod tests {",
        "  fn handle_core_event() { let _ = win.is_focused(); }",
        "}",
      ].join("\n"),
    );
    writeFileSync(
      path.join(fakeRepo, "crates/alolite-desktop/src/tray.rs"),
      [
        "impl TrayController {",
        "  pub fn handle_core_event(&self, event: &CoreEvent) {",
        "    let _ = self.item.set_checked(true);",
        '    let _ = self.item.set_text("on");',
        "  }",
        "  pub fn sync_visibility_label(&self) {",
        '    let _ = self.item.set_text("off");',
        "  }",
        "}",
      ].join("\n"),
    );
    writeFileSync(
      path.join(fakeRepo, "crates/alolite-desktop/src/events.rs"),
      [
        "impl CoreEventSink for TauriEventSink {",
        "  fn emit(&self, event: CoreEvent) {",
        "    let _ = win.is_focused();",
        "  }",
        "}",
      ].join("\n"),
    );

    const hits = checkEventSinkNoDirectWindowQueries(fakeRepo);
    expect(hits.map((h) => ({ rule: h.rule, location: h.location }))).toEqual([
      {
        rule: "event-sink-no-direct-window-queries",
        location: "crates/alolite-desktop/src/events.rs:3",
      },
      {
        rule: "event-sink-no-direct-window-queries",
        location: "crates/alolite-desktop/src/notifications.rs:4",
      },
      {
        rule: "event-sink-no-direct-window-queries",
        location: "crates/alolite-desktop/src/notifications.rs:5",
      },
      {
        rule: "event-sink-no-direct-window-queries",
        location: "crates/alolite-desktop/src/notifications.rs:6",
      },
      {
        rule: "event-sink-no-direct-window-queries",
        location: "crates/alolite-desktop/src/tray.rs:3",
      },
      {
        rule: "event-sink-no-direct-window-queries",
        location: "crates/alolite-desktop/src/tray.rs:4",
      },
    ]);
  });

  it("evaluateZaloHostsInEndpointsOnly flags hardcoded Zalo URLs outside protocol/endpoints.rs and ignores tests/comments", () => {
    const bad = [
      "// https://tt-group-wpa.chat.zalo.me/api/poll/create in comment is ignored",
      'let url = "https://tt-group-wpa.chat.zalo.me/api/poll/create";',
      "#[cfg(test)]",
      "mod tests {",
      '  const TEST_URL: &str = "https://tt-group-wpa.chat.zalo.me/api/poll/create";',
      "}",
    ].join("\n");

    const hits = evaluateZaloHostsInEndpointsOnly(
      "crates/alolite-core/src/protocol/messaging/polls.rs",
      bad,
    );
    expect(hits).toHaveLength(1);
    expect(hits[0]?.rule).toBe("zalo-hosts-in-endpoints-only");
    expect(hits[0]?.location).toBe("crates/alolite-core/src/protocol/messaging/polls.rs:2");

    expect(
      evaluateZaloHostsInEndpointsOnly("crates/alolite-core/src/protocol/endpoints.rs", bad),
    ).toEqual([]);
  });

  it("evaluateTypedTauriCommandErrors flags #[tauri::command] returning Result<_, String> and allows CoreErrorDto", () => {
    const source = [
      "#[tauri::command]",
      "pub async fn bad_cmd() -> Result<(), String> {",
      "  Ok(())",
      "}",
      "#[tauri::command]",
      "pub async fn good_cmd() -> Result<(), CoreErrorDto> {",
      "  Ok(())",
      "}",
      "#[tauri::command]",
      "pub async fn good_map_cmd() -> Result<HashMap<String, String>, CoreErrorDto> {",
      "  Ok(HashMap::new())",
      "}",
    ].join("\n");
    const hits = evaluateTypedTauriCommandErrors("crates/alolite-desktop/src/commands.rs", source);
    expect(hits).toHaveLength(1);
    expect(hits[0]?.rule).toBe("typed-tauri-command-errors");
    expect(hits[0]?.message).toContain("bad_cmd");
  });

  it("evaluateNoStringErrorClassification flags Vietnamese substring matching and ignores tests", () => {
    const source = [
      'if lower.contains("không hợp lệ") { return Some(Self::InvalidInput); }',
      'if lower.contains("invalid") { return Some(Self::InvalidInput); }',
      "#[cfg(test)]",
      "mod tests {",
      '  fn t() { let _ = "x".contains("không hợp lệ"); }',
      "}",
    ].join("\n");
    const hits = evaluateNoStringErrorClassification("crates/alolite-core/src/core/ipc.rs", source);
    expect(hits).toHaveLength(1);
    expect(hits[0]?.rule).toBe("no-string-error-classification");
    expect(hits[0]?.location).toBe("crates/alolite-core/src/core/ipc.rs:1");
  });

  it("evaluateVietnameseInErrorConstructors flags Vietnamese bail!/Err/CoreErrorDto/TypedCoreError literals while ignoring non-error strings", () => {
    const source = [
      'let label = "[Tập tin]";',
      'anyhow::bail!("ID không hợp lệ");',
      'anyhow::bail!("invalid id");',
      'return Err(CoreErrorDto::invalid_input("Đường dẫn ảnh trống."));',
      "return Err(CoreErrorDto::new(",
      "  CoreErrorCode::Storage,",
      '  format!("Không thể đọc tệp: {e}"),',
      "));",
      'let _ = TypedCoreError::new(CoreErrorCode::Internal, "Lỗi nội bộ");',
      "return Err(ack",
      "  .error_message",
      '  .unwrap_or_else(|| "Không thể chặn người dùng".into()));',
      "#[cfg(test)]",
      "mod tests {",
      '  fn t() -> anyhow::Result<()> { anyhow::bail!("Lỗi test"); }',
      "}",
    ].join("\n");
    const hits = evaluateVietnameseInErrorConstructors(
      "crates/alolite-core/src/protocol/business/product.rs",
      source,
    );
    expect(hits.map((h) => h.location)).toEqual([
      "crates/alolite-core/src/protocol/business/product.rs:2",
      "crates/alolite-core/src/protocol/business/product.rs:4",
      "crates/alolite-core/src/protocol/business/product.rs:5",
      "crates/alolite-core/src/protocol/business/product.rs:9",
      "crates/alolite-core/src/protocol/business/product.rs:10",
    ]);
  });

  it("evaluateNoFromErrorInDispatch flags CoreErrorDto::from_error and allows from_anyhow", () => {
    const source = [
      "// CoreErrorDto::from_error in comment is ignored",
      "self.pin_thread().await.map_err(CoreErrorDto::from_error)?;",
      "self.pin_thread().await.map_err(CoreErrorDto::from_anyhow)?;",
      "#[cfg(test)]",
      "mod tests {",
      "  fn t() { let _ = CoreErrorDto::from_error; }",
      "}",
    ].join("\n");
    const hits = evaluateNoFromErrorInDispatch(
      "crates/alolite-core/src/core/engine/dispatch.rs",
      source,
    );
    expect(hits).toHaveLength(1);
    expect(hits[0]?.rule).toBe("no-from-error-in-dispatch");
    expect(hits[0]?.location).toBe("crates/alolite-core/src/core/engine/dispatch.rs:2");
  });

  it("AST precision regressions: ignores string/block-comment traps and helper calls inside Err(...)", () => {
    const asyncFs = [
      "pub async fn ok() {",
      "  /* std::fs::remove_file(&p); */",
      '  let msg = "std::fs::remove_file(&p)";',
      "}",
    ].join("\n");
    expect(evaluateCoreAsyncBlockingFs("core/engine/sample.rs", asyncFs)).toEqual([]);

    const dropStd = [
      "fn f() {",
      "  drop(self.guard.take());",
      "  std::mem::drop(do_work());",
      "}",
    ].join("\n");
    expect(evaluateDropCallSwallowing("core/sample.rs", dropStd).map((h) => h.location)).toEqual([
      "core/sample.rs:3",
    ]);

    const tauriStdString = [
      "#[tauri::command]",
      "#[allow(clippy::too_many_arguments)]",
      "pub async fn bad_std_string() -> Result<(), std::string::String> {",
      "  Ok(())",
      "}",
    ].join("\n");
    expect(
      evaluateTypedTauriCommandErrors("crates/alolite-desktop/src/commands.rs", tauriStdString).map(
        (h) => h.location,
      ),
    ).toEqual(["crates/alolite-desktop/src/commands.rs:1"]);

    const errHelper = [
      'let _ = Err(self.handle_poll_rpc_error("create_poll", &err, "Không thể tạo bình chọn").await);',
      'let _ = Err(format!("Không thể tạo bình chọn"));',
    ].join("\n");
    expect(
      evaluateVietnameseInErrorConstructors(
        "crates/alolite-core/src/core/engine/polls.rs",
        errHelper,
      ).map((h) => h.location),
    ).toEqual(["crates/alolite-core/src/core/engine/polls.rs:2"]);
  });

  it("handles leading :: paths, nested sync fn vs async blocks, turbofish drop, compound Err(...), and inner #![cfg(test)]", () => {
    const asyncCases = [
      "pub async fn outer(p: &std::path::Path) {",
      "  fn sync_helper(p: &std::path::Path) {",
      "    let _ = std::fs::remove_file(p);",
      "  }",
      "}",
      "pub fn spawn_async(p: std::path::PathBuf) {",
      "  let _ = async move { let _ = ::std::fs::remove_file(&p); };",
      "}",
    ].join("\n");
    expect(
      evaluateCoreAsyncBlockingFs("core/engine/sample.rs", asyncCases).map((h) => h.location),
    ).toEqual(["core/engine/sample.rs:7"]);

    const turboDrop = [
      "fn f() {",
      "  drop::<Result<(), ()>>(do_work());",
      "  ::std::mem::drop(do_work());",
      "}",
    ].join("\n");
    expect(evaluateDropCallSwallowing("core/sample.rs", turboDrop).map((h) => h.location)).toEqual([
      "core/sample.rs:2",
      "core/sample.rs:3",
    ]);

    const compoundErr = [
      'let _ = Err(if cond { "Lỗi mạng".into() } else { "ok".into() });',
      '::anyhow::bail!("Lỗi kết nối");',
    ].join("\n");
    expect(
      evaluateVietnameseInErrorConstructors(
        "crates/alolite-core/src/core/sample.rs",
        compoundErr,
      ).map((h) => h.location),
    ).toEqual([
      "crates/alolite-core/src/core/sample.rs:1",
      "crates/alolite-core/src/core/sample.rs:2",
    ]);

    const innerCfgTest = [
      "#![cfg(test)]",
      'let _ = ::std::fs::read_to_string("session.json");',
    ].join("\n");
    expect(
      evaluateAppPathsRules("crates/alolite-core/src/test_only.rs", innerCfgTest, false),
    ).toEqual([]);
  });
});

describe("evaluateNoMixedRustTypesOrConstantsInLogic", () => {
  it("flags heavy logic file with >= 4 pub const or >= 8 pure public DTOs", () => {
    const padding = "\n".repeat(405);
    const withConsts = `${padding}pub const A: u8 = 1;\npub const B: u8 = 2;\npub const C: u8 = 3;\npub const D: u8 = 4;\n`;
    const hitsConsts = evaluateNoMixedRustTypesOrConstantsInLogic(
      "crates/alolite-core/src/protocol/example.rs",
      withConsts,
    );
    expect(hitsConsts).toHaveLength(1);
    expect(hitsConsts[0]?.rule).toBe("no-mixed-rust-types-or-constants-in-logic");

    const withTypes = `${padding}${Array.from({ length: 8 }, (_, i) => `pub struct Dto${i} { pub id: String }`).join("\n")}\n`;
    const hitsTypes = evaluateNoMixedRustTypesOrConstantsInLogic(
      "crates/alolite-core/src/protocol/example.rs",
      withTypes,
    );
    expect(hitsTypes).toHaveLength(1);
    expect(hitsTypes[0]?.rule).toBe("no-mixed-rust-types-or-constants-in-logic");
  });

  it("ignores dedicated types.rs/constants.rs and stateful structs with private fields", () => {
    const padding = "\n".repeat(405);
    const stateful = `${padding}${Array.from({ length: 8 }, (_, i) => `pub struct State${i} { inner: String }`).join("\n")}\n`;
    expect(
      evaluateNoMixedRustTypesOrConstantsInLogic(
        "crates/alolite-core/src/protocol/example.rs",
        stateful,
      ),
    ).toEqual([]);
    expect(
      evaluateNoMixedRustTypesOrConstantsInLogic(
        "crates/alolite-core/src/protocol/example/types.rs",
        `${padding}${Array.from({ length: 8 }, (_, i) => `pub struct Dto${i} { pub id: String }`).join("\n")}\n`,
      ),
    ).toEqual([]);
  });
});
