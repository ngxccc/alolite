import { describe, expect, test } from "bun:test";
import { mkdtempSync, mkdirSync, rmSync, writeFileSync } from "node:fs";
import os from "node:os";
import path from "node:path";
import {
  checkFileSize,
  countRustProductionLines,
  findApproachingLimitFiles,
  MAX_PRODUCTION_LINES,
  WARN_PRODUCTION_LINES,
} from "./file-size.ts";

function makeTempRepo(): string {
  return mkdtempSync(path.join(os.tmpdir(), "alolite-file-size-test-"));
}

function writeRepoFile(root: string, relPath: string, content: string): void {
  const fullPath = path.join(root, relPath);
  mkdirSync(path.dirname(fullPath), { recursive: true });
  writeFileSync(fullPath, content, "utf8");
}

function repeatLines(line: string, count: number): string {
  return `${Array.from({ length: count }, () => line).join("\n")}\n`;
}

describe("countRustProductionLines", () => {
  test("counts production lines excluding inline #[cfg(test)] modules", () => {
    const prod = repeatLines("pub fn f() {}", 40);
    const tests = `#[cfg(test)]\nmod tests {\n${repeatLines("    fn t() {}", 80)}}\n`;
    const count = countRustProductionLines(prod + tests);
    expect(count).toBe(40);
  });
});

describe("checkFileSize", () => {
  test("passes when Rust and Desktop TS/TSX files are at or under 1,000 production lines", () => {
    const root = makeTempRepo();
    try {
      writeRepoFile(
        root,
        "crates/sample/src/ok.rs",
        repeatLines("const X: u32 = 1;", MAX_PRODUCTION_LINES),
      );
      writeRepoFile(
        root,
        "apps/desktop/src/ok.tsx",
        repeatLines("export const x = 1;", MAX_PRODUCTION_LINES),
      );
      expect(checkFileSize(root)).toEqual([]);
    } finally {
      rmSync(root, { recursive: true, force: true });
    }
  });

  test("flags Rust files exceeding 1,000 production lines", () => {
    const root = makeTempRepo();
    try {
      writeRepoFile(
        root,
        "crates/sample/src/too_big.rs",
        repeatLines("const X: u32 = 1;", MAX_PRODUCTION_LINES + 1),
      );
      const violations = checkFileSize(root);
      expect(violations).toHaveLength(1);
      expect(violations[0]?.rule).toBe("file-size-limit");
      expect(violations[0]?.location).toBe("crates/sample/src/too_big.rs");
    } finally {
      rmSync(root, { recursive: true, force: true });
    }
  });

  test("ignores inline #[cfg(test)] blocks and dedicated Rust test files", () => {
    const root = makeTempRepo();
    try {
      const rustWithBigTest =
        repeatLines("const X: u32 = 1;", 900) +
        `#[cfg(test)]\nmod tests {\n${repeatLines("    const T: u32 = 1;", 300)}}\n`;
      writeRepoFile(root, "crates/sample/src/with_tests.rs", rustWithBigTest);
      writeRepoFile(
        root,
        "crates/sample/src/foo_tests.rs",
        repeatLines("const T: u32 = 1;", MAX_PRODUCTION_LINES + 200),
      );
      writeRepoFile(
        root,
        "crates/sample/src/tests.rs",
        repeatLines("const T: u32 = 1;", MAX_PRODUCTION_LINES + 200),
      );
      writeRepoFile(
        root,
        "crates/sample/tests/integration.rs",
        repeatLines("const T: u32 = 1;", MAX_PRODUCTION_LINES + 200),
      );
      expect(checkFileSize(root)).toEqual([]);
    } finally {
      rmSync(root, { recursive: true, force: true });
    }
  });

  test("flags oversized Desktop TS/TSX files while excluding tests and generated files", () => {
    const root = makeTempRepo();
    try {
      writeRepoFile(
        root,
        "apps/desktop/src/big.tsx",
        repeatLines("export const y = 1;", MAX_PRODUCTION_LINES + 5),
      );
      writeRepoFile(
        root,
        "apps/desktop/src/big.test.tsx",
        repeatLines("export const t = 1;", MAX_PRODUCTION_LINES + 50),
      );
      writeRepoFile(
        root,
        "apps/desktop/src/big.spec.ts",
        repeatLines("export const s = 1;", MAX_PRODUCTION_LINES + 50),
      );
      writeRepoFile(
        root,
        "apps/desktop/src/ipc.generated.ts",
        repeatLines("export type G = string;", MAX_PRODUCTION_LINES + 500),
      );
      const violations = checkFileSize(root);
      expect(violations).toHaveLength(1);
      expect(violations[0]?.rule).toBe("file-size-limit");
      expect(violations[0]?.location).toBe("apps/desktop/src/big.tsx");
    } finally {
      rmSync(root, { recursive: true, force: true });
    }
  });
});

describe("findApproachingLimitFiles", () => {
  test("reports only touched production files between 850 and 1,000 lines sorted descending", () => {
    const root = makeTempRepo();
    try {
      writeRepoFile(
        root,
        "crates/sample/src/below.rs",
        repeatLines("const X: u32 = 1;", WARN_PRODUCTION_LINES - 1),
      );
      writeRepoFile(root, "crates/sample/src/hot.rs", repeatLines("const X: u32 = 1;", 960));
      writeRepoFile(
        root,
        "crates/sample/src/over.rs",
        repeatLines("const X: u32 = 1;", MAX_PRODUCTION_LINES + 10),
      );
      writeRepoFile(root, "crates/sample/src/foo_tests.rs", repeatLines("const T: u32 = 1;", 920));
      writeRepoFile(
        root,
        "apps/desktop/src/near.tsx",
        repeatLines("export const x = 1;", WARN_PRODUCTION_LINES),
      );
      writeRepoFile(
        root,
        "apps/desktop/src/near.test.tsx",
        repeatLines("export const t = 1;", 950),
      );

      const approaching = findApproachingLimitFiles(root, [
        "crates/sample/src/below.rs",
        "crates/sample/src/hot.rs",
        "crates/sample/src/over.rs",
        "crates/sample/src/foo_tests.rs",
        "apps/desktop/src/near.tsx",
        "apps/desktop/src/near.test.tsx",
        "crates/sample/src/deleted.rs",
      ]);

      expect(approaching).toEqual([
        { path: "crates/sample/src/hot.rs", lines: 960, headroom: 40, kind: "rust" },
        {
          path: "apps/desktop/src/near.tsx",
          lines: WARN_PRODUCTION_LINES,
          headroom: MAX_PRODUCTION_LINES - WARN_PRODUCTION_LINES,
          kind: "desktop-ts",
        },
      ]);
    } finally {
      rmSync(root, { recursive: true, force: true });
    }
  });
});
