import { describe, expect, it } from "bun:test";
import { evaluateCommentHygiene } from "./comment-hygiene.ts";

describe("comment hygiene guardrails", () => {
  it("enforces comment hygiene in Rust and TS while allowing tracked TODOs, SAFETY, and short contracts", () => {
    const badRust = [
      "// ========== SECTION ==========",
      "// FIXME: broken",
      "// TODO: fix later",
      "// Ghi chú tiếng Việt",
      "/// # Wire Response Example",
      "/// ```json",
      '/// { "display_name": "Ngọc Trần" }',
      "/// ```",
      "/// Line 5",
      "/// Line 6",
      "/// Line 7",
      "/// Decoded from `pc-dist/shared-worker.06caa1ffa528545b8f43.js`",
      "pub fn demo() {}",
    ].join("\n");

    const rustHits = evaluateCommentHygiene("crates/alolite-core/src/demo.rs", badRust, "rust");
    expect(rustHits.some((h) => h.message.includes("banner"))).toBe(true);
    expect(rustHits.filter((h) => h.message.includes("untracked"))).toHaveLength(2);
    expect(rustHits.some((h) => h.message.includes("Vietnamese prose"))).toBe(true);
    expect(rustHits.some((h) => h.message.includes("fenced code"))).toBe(true);
    expect(rustHits.some((h) => h.message.includes("bloated rustdoc section heading"))).toBe(true);
    expect(rustHits.some((h) => h.message.includes("max 6"))).toBe(true);
    expect(rustHits.some((h) => h.message.includes("bundle"))).toBe(true);

    const goodRust = [
      "// SAFETY: raw pointer is non-null and initialized above.",
      "// TODO(#142): remove fallback once 2FA lands.",
      '// Server echoes "Đã thu hồi" verbatim when recalled.',
      "/// INV-4: upsert deduplicates by msg_id.",
      "/// Returns an error if the transaction fails.",
      "pub fn upsert() {}",
    ].join("\n");
    expect(evaluateCommentHygiene("crates/alolite-core/src/good.rs", goodRust, "rust")).toEqual([]);

    const badTs = ["// eslint-disable-next-line", "// @ts-ignore", "/* oxlint-disable */"].join(
      "\n",
    );
    expect(evaluateCommentHygiene("apps/desktop/src/demo.ts", badTs, "ts")).toHaveLength(3);

    const goodTs = [
      '/// <reference types="vite/client" />',
      "// Keep offline until user clicks QR refresh.",
    ].join("\n");
    expect(evaluateCommentHygiene("apps/desktop/src/good.ts", goodTs, "ts")).toEqual([]);
  });

  it("ignores regex and string literals containing comment-like sequences in TS", () => {
    const tsCode = [
      "const RE = /eslint-disable|@ts-ignore/;",
      'const url = "https://example.com // TODO not a comment";',
      "const ok = 1; // TODO(#123): tracked inline comment",
      "const bad = 2; // TODO untracked inline comment",
    ].join("\n");
    const hits = evaluateCommentHygiene("scripts/sample.ts", tsCode, "ts");
    expect(hits).toHaveLength(1);
    expect(hits[0]?.location).toBe("scripts/sample.ts:4");

    const jsxComments = [
      "/** ====== */",
      "export function Box() {",
      "  return <div>{/* TODO untracked jsx comment */}</div>;",
      "}",
    ].join("\n");
    const jsxHits = evaluateCommentHygiene(
      "apps/desktop/src/features/chat/box.tsx",
      jsxComments,
      "ts",
    );
    expect(jsxHits.map((h) => h.location)).toEqual([
      "apps/desktop/src/features/chat/box.tsx:1",
      "apps/desktop/src/features/chat/box.tsx:3",
    ]);
  });

  it("ignores Rust string/raw-string literals containing comment-like sequences and catches multi-line block comments", () => {
    const rustCode = [
      'const S: &str = "// TODO not a comment";',
      'const RAW: &str = r#"/* Ghi chú tiếng Việt */"#;',
      "const MULT: usize = 2",
      "  * 3;",
      "/*",
      " * TODO untracked block comment",
      " */",
    ].join("\n");
    const hits = evaluateCommentHygiene("crates/alolite-core/src/sample.rs", rustCode, "rust");
    expect(hits).toHaveLength(1);
    expect(hits[0]?.location).toBe("crates/alolite-core/src/sample.rs:6");
  });

  it("enforces the 6-line doc cap on multi-line /** ... */ block doc comments", () => {
    const blockDoc = [
      "/**",
      " * Line 2",
      " * Line 3",
      " * Line 4",
      " * Line 5",
      " * Line 6",
      " * Line 7",
      " */",
      "pub fn bloated() {}",
    ].join("\n");
    const hits = evaluateCommentHygiene("crates/alolite-core/src/block_doc.rs", blockDoc, "rust");
    expect(hits.some((h) => h.message.includes("max 6"))).toBe(true);
  });
});
