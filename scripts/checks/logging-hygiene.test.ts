import { afterEach, describe, expect, it } from "bun:test";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { checkLoggingHygiene, evaluateLoggingHygiene } from "./logging-hygiene.ts";

const tempRepos: string[] = [];

afterEach(() => {
  while (tempRepos.length > 0) {
    const dir = tempRepos.pop();
    if (dir) rmSync(dir, { recursive: true, force: true });
  }
});

describe("logging hygiene guardrails", () => {
  it("catches println!, eprintln!, print!, eprint!, and dbg! in production Rust code", () => {
    const sample = [
      'println!("hi");',
      'eprintln!("err");',
      'print!("part");',
      'eprint!("epart");',
      "dbg!(value);",
    ].join("\n");

    const hits = evaluateLoggingHygiene("crates/alolite-core/src/protocol/socket.rs", sample);
    expect(hits.map((h) => h.location)).toEqual([
      "crates/alolite-core/src/protocol/socket.rs:1",
      "crates/alolite-core/src/protocol/socket.rs:2",
      "crates/alolite-core/src/protocol/socket.rs:3",
      "crates/alolite-core/src/protocol/socket.rs:4",
      "crates/alolite-core/src/protocol/socket.rs:5",
    ]);
    expect(hits[4]?.message).toContain("dbg!");
  });

  it("allows print_stdout/print_stderr only with matching clippy allow + reason, and rejects dbg! or unreasoned/mismatched allows", () => {
    const sample = [
      "#[allow(",
      "    clippy::print_stdout,",
      '    reason = "explicit CLI stdout"',
      ")]",
      "fn ok_cli(text: &str) {",
      '    println!("{text}");',
      "}",
      "#[allow(clippy::print_stdout)]",
      "fn missing_reason() {",
      '    println!("no reason");',
      "}",
      '#[allow(clippy::print_stdout, reason = "wrong stream")]',
      "fn mismatched_stream() {",
      '    eprintln!("stderr");',
      "}",
      '#[allow(clippy::dbg_macro, reason = "never allowed")]',
      "fn banned_dbg(x: i32) {",
      "    dbg!(x);",
      "}",
      "fn leaking_after_ok() {",
      '    println!("leaked");',
      "}",
    ].join("\n");

    const hits = evaluateLoggingHygiene("crates/alolite-core/src/bin/alolite-mcp.rs", sample);
    expect(hits.map((h) => h.location)).toEqual([
      "crates/alolite-core/src/bin/alolite-mcp.rs:10",
      "crates/alolite-core/src/bin/alolite-mcp.rs:14",
      "crates/alolite-core/src/bin/alolite-mcp.rs:18",
      "crates/alolite-core/src/bin/alolite-mcp.rs:21",
    ]);
  });

  it("ignores comments, string literals, and #[cfg(test)] blocks", () => {
    const sample = [
      '// eprintln!("commented out")',
      'let msg = "eprintln!(\\"inside string\\")";',
      'let macro_name = "dbg!(x)";',
      "#[cfg(test)]",
      "mod tests {",
      "    fn test_helper() {",
      '        eprintln!("allowed in tests");',
      "        let _ = is_dev_mode();",
      "    }",
      "}",
    ].join("\n");

    const hits = evaluateLoggingHygiene("crates/alolite-desktop/src/main.rs", sample);
    expect(hits).toEqual([]);
  });

  it("checks repository exemptions for logger.rs, maintenance.rs, and tests.rs", () => {
    const fakeRepo = mkdtempSync(path.join(tmpdir(), "alolite-log-hygiene-"));
    tempRepos.push(fakeRepo);
    mkdirSync(path.join(fakeRepo, "crates/alolite-core/src/common"), { recursive: true });
    mkdirSync(path.join(fakeRepo, "crates/alolite-core/src/core/engine"), { recursive: true });
    mkdirSync(path.join(fakeRepo, "crates/alolite-desktop/src"), { recursive: true });

    writeFileSync(
      path.join(fakeRepo, "crates/alolite-core/src/common/logger.rs"),
      'pub fn emit() { eprintln!("[I/core] ok"); let _ = is_dev_mode(); }\n',
    );
    writeFileSync(
      path.join(fakeRepo, "crates/alolite-core/src/core/engine/maintenance.rs"),
      "pub fn snap() -> bool { crate::logger::is_dev_mode() }\n",
    );
    writeFileSync(
      path.join(fakeRepo, "crates/alolite-core/src/core/engine/background.rs"),
      "pub fn bg() -> bool { crate::logger::is_dev_mode() }\n",
    );
    writeFileSync(
      path.join(fakeRepo, "crates/alolite-core/src/core/engine/tests.rs"),
      'pub fn t() { println!("ignored"); let _ = is_dev_mode(); }\n',
    );
    writeFileSync(
      path.join(fakeRepo, "crates/alolite-desktop/src/commands.rs"),
      'pub fn cmd() { println!("leaked"); }\n',
    );

    const hits = checkLoggingHygiene(fakeRepo);
    expect(hits.map((h) => h.location)).toEqual([
      "crates/alolite-core/src/core/engine/background.rs:1",
      "crates/alolite-desktop/src/commands.rs:1",
    ]);
  });

  it("blocks RedactedUrl::raw_for_dump outside transport.rs and unredacted secret log lines", () => {
    const sample = [
      'let u = RedactedUrl::raw_for_dump("https://example.com");',
      'logger::log_tag("auth", LogLevel::Debug, &format!("sek={zpw_sek}"));',
      'logger::log_tag("auth", LogLevel::Debug, &format!("sek={}", redact_secret(&zpw_sek)));',
    ].join("\n");

    const hits = evaluateLoggingHygiene("crates/alolite-core/src/protocol/auth/login.rs", sample);
    expect(hits.map((h) => h.location)).toEqual([
      "crates/alolite-core/src/protocol/auth/login.rs:1",
      "crates/alolite-core/src/protocol/auth/login.rs:2",
    ]);
  });

  it("continues scanning production code after inline #[cfg(test)] and allows metadata-only secret length logs", () => {
    const sample = [
      "#[cfg(test)]",
      "mod tests {",
      '    fn t() { println!("ok in test"); }',
      "}",
      "pub fn prod(s: &Session) {",
      '    logger::log_tag("auth", LogLevel::Debug, &format!("zpw_sek={} chars", s.zpw_sek.as_ref().map_or(0, |v| v.len())));',
      '    logger::log_tag("auth", LogLevel::Info, "Loaded zpw_enk session key");',
      '    println!("leaked after cfg(test)");',
      "}",
    ].join("\n");
    const hits = evaluateLoggingHygiene("crates/alolite-core/src/protocol/auth/login.rs", sample);
    expect(hits.map((h) => h.location)).toEqual([
      "crates/alolite-core/src/protocol/auth/login.rs:8",
    ]);
  });

  it("catches unredacted secrets beside sibling .len() args, method-style log calls, and honors #[expect] and match-arm #[cfg(test)]", () => {
    const sample = [
      'logger::log_tag("auth", LogLevel::Debug, &format!("n={} leak={}", other.len(), s.zpw_sek.as_ref().unwrap()));',
      'self.emit_tag("auth", LogLevel::Debug, &format!("sek={zpw_sek}"));',
      '#[expect(clippy::print_stdout, reason = "explicit CLI output")]',
      'fn ok_expect() { println!("ok"); }',
      "fn ok_match(x: u8) {",
      "  match x {",
      "    #[cfg(test)]",
      '    1 => println!("test arm"),',
      "    _ => {}",
      "  }",
      "}",
    ].join("\n");
    const hits = evaluateLoggingHygiene("crates/alolite-core/src/protocol/auth/login.rs", sample);
    expect(hits.map((h) => h.location)).toEqual([
      "crates/alolite-core/src/protocol/auth/login.rs:1",
      "crates/alolite-core/src/protocol/auth/login.rs:2",
    ]);
  });
});
