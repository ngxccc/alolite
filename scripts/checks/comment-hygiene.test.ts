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
});
