import { evaluateNoDuplicateCommonHelpers } from "./checks/rust-boundaries.ts";
import {
  evaluateNoDuplicateSharedUtils,
  evaluateNoMixedTypesOrConstantsInLogic,
} from "./checks/frontend-hygiene.ts";
import { describe, expect, it } from "bun:test";
import path from "node:path";
import { runAllArchitectureChecks } from "./check-architecture.ts";

const REPO_ROOT = path.resolve(import.meta.dir, "..");

describe("check-architecture guardrails", () => {
  it("passes cleanly on the live repository", () => {
    expect(runAllArchitectureChecks(REPO_ROOT)).toEqual([]);
  }, 20_000);

  it("flags duplicate Rust clock, hex, and diacritic helpers outside canonical modules", () => {
    const bad = `
      fn now() -> u64 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs()
      }
      fn to_hex(b: &[u8]) -> String {
        format!("{:02x}", b[0])
      }
      fn strip_vn_diacritics(s: &str) -> String { s.to_string() }
      fn check(u: &str) -> bool { u.starts_with("http://") || u.starts_with("https://") }
      fn upgrade(u: &str) -> String { u.replace("http://", "https://") }
    `;
    const hits = evaluateNoDuplicateCommonHelpers("crates/alolite-core/src/protocol/foo.rs", bad);
    expect(hits.map((h) => h.rule)).toEqual([
      "no-raw-unix-epoch-outside-clock",
      "no-handrolled-hex-format",
      "no-handrolled-http-scheme-check",
      "no-handrolled-http-upgrade",
      "no-duplicate-vn-diacritics",
    ]);
    expect(
      evaluateNoDuplicateCommonHelpers("crates/alolite-core/src/common/clock.rs", bad).some(
        (h) => h.rule === "no-raw-unix-epoch-outside-clock",
      ),
    ).toBe(false);
  });

  it("flags duplicate TS Vietnamese folding and clampZoom outside shared modules", () => {
    const bad = `
      const x = s.normalize("NFD");
      export function clampZoom(v: number) { return v; }
    `;
    const hits = evaluateNoDuplicateSharedUtils("apps/desktop/src/features/chat/foo.ts", bad);
    expect(hits.map((h) => h.rule)).toEqual([
      "no-handrolled-vietnamese-folding",
      "no-duplicate-clamp-zoom",
    ]);
    expect(
      evaluateNoDuplicateSharedUtils("apps/desktop/src/shared/utils/text.ts", bad).some(
        (h) => h.rule === "no-handrolled-vietnamese-folding",
      ),
    ).toBe(false);
    expect(
      evaluateNoDuplicateSharedUtils("apps/desktop/src/shared/lib/zoom.ts", bad).some(
        (h) => h.rule === "no-duplicate-clamp-zoom",
      ),
    ).toBe(false);
  });

  it("flags exported types and UPPER_CASE constants declared inside logic modules", () => {
    const bad = `
      export interface FooBar { x: number; }
      export const MAX_ITEMS = 10;
      export type { Baz } from "./foo.types";
    `;
    const hits = evaluateNoMixedTypesOrConstantsInLogic(
      "apps/desktop/src/shared/domain/foo.ts",
      bad,
    );
    expect(hits.map((h) => h.rule)).toEqual([
      "no-mixed-types-or-constants-in-logic",
      "no-mixed-types-or-constants-in-logic",
    ]);
    expect(
      evaluateNoMixedTypesOrConstantsInLogic("apps/desktop/src/shared/domain/foo.types.ts", bad),
    ).toEqual([]);
    expect(
      evaluateNoMixedTypesOrConstantsInLogic(
        "apps/desktop/src/shared/domain/foo.constants.ts",
        bad,
      ),
    ).toEqual([]);
  });
});
