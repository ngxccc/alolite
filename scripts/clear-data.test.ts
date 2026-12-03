import { describe, expect, test } from "bun:test";
import { existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import os from "node:os";
import path from "node:path";

import { clearData, parseArgs, resolveClearTargets, TAURI_IDENTIFIER } from "./clear-data.ts";

describe("parseArgs", () => {
  test("parses --dry-run and --data-dir forms", () => {
    expect(parseArgs([])).toEqual({ dryRun: false, dataDir: undefined, help: false });
    expect(parseArgs(["--dry-run", "--data-dir", "/tmp/alolite-test"])).toEqual({
      dryRun: true,
      dataDir: "/tmp/alolite-test",
      help: false,
    });
    expect(parseArgs(["--data-dir=/tmp/custom"])).toEqual({
      dryRun: false,
      dataDir: "/tmp/custom",
      help: false,
    });
    expect(parseArgs(["--help"])).toEqual({ dryRun: false, dataDir: undefined, help: true });
  });

  test("rejects unknown options and missing --data-dir path", () => {
    expect(() => parseArgs(["--bogus"])).toThrow();
    expect(() => parseArgs(["--data-dir"])).toThrow();
    expect(() => parseArgs(["--data-dir="])).toThrow();
  });
});

describe("resolveClearTargets", () => {
  test("resolves default and XDG paths on linux", () => {
    const defaultTargets = resolveClearTargets({
      platform: "linux",
      env: {},
      homeDir: "/home/alice",
      repoRoot: "/repo/alolite",
    });
    expect(defaultTargets).toContain("/home/alice/.local/share/alolite");
    expect(defaultTargets).toContain(`/home/alice/.local/share/${TAURI_IDENTIFIER}`);
    expect(defaultTargets).toContain(`/home/alice/.cache/${TAURI_IDENTIFIER}`);
    expect(defaultTargets).toContain("/repo/alolite/zalo_history.db");
    expect(defaultTargets).toContain("/repo/alolite/alolite.log");
    expect(defaultTargets).toContain("/repo/alolite/alolite.log.1");

    const xdgTargets = resolveClearTargets({
      platform: "linux",
      env: { XDG_DATA_HOME: "/xdg/data", XDG_CACHE_HOME: "/xdg/cache" },
      homeDir: "/home/alice",
      repoRoot: "/repo/alolite",
    });
    expect(xdgTargets).toContain("/xdg/data/alolite");
    expect(xdgTargets).toContain(`/xdg/data/${TAURI_IDENTIFIER}`);
    expect(xdgTargets).toContain(`/xdg/cache/${TAURI_IDENTIFIER}`);
  });

  test("resolves macOS and Windows targets", () => {
    const macTargets = resolveClearTargets({
      platform: "darwin",
      env: {},
      homeDir: "/Users/alice",
      repoRoot: "/repo/alolite",
    });
    expect(macTargets).toContain("/Users/alice/Library/Application Support/alolite");
    expect(macTargets).toContain(`/Users/alice/Library/Application Support/${TAURI_IDENTIFIER}`);
    expect(macTargets).toContain(`/Users/alice/Library/Caches/${TAURI_IDENTIFIER}`);

    const winTargets = resolveClearTargets({
      platform: "win32",
      env: { LOCALAPPDATA: "C:\\Users\\Alice\\AppData\\Local" },
      homeDir: "C:\\Users\\Alice",
      repoRoot: "C:\\repo\\alolite",
    });
    expect(winTargets).toContain(path.resolve("C:\\Users\\Alice\\AppData\\Local", "alolite"));
    expect(winTargets).toContain(
      path.resolve("C:\\Users\\Alice\\AppData\\Local", TAURI_IDENTIFIER),
    );
  });

  test("limits targets to explicit dataDir when specified", () => {
    const targets = resolveClearTargets({
      platform: "linux",
      env: {},
      homeDir: "/home/alice",
      repoRoot: "/repo/alolite",
      dataDir: "custom-profile",
    });
    expect(targets).toEqual([path.resolve("/repo/alolite", "custom-profile")]);
  });
});

describe("clearData", () => {
  test("respects dryRun, deletes existing targets, and preserves siblings and unsafe roots", () => {
    const tmpRoot = mkdtempSync(path.join(os.tmpdir(), "alolite-clear-data-test-"));
    try {
      const homeDir = path.join(tmpRoot, "home");
      const repoRoot = path.join(tmpRoot, "repo");
      const appData = path.join(homeDir, ".local", "share", "alolite");
      const desktopEntry = path.join(homeDir, ".local", "share", "applications", "alolite.desktop");
      const keepFile = path.join(repoRoot, "Cargo.toml");
      const legacyDb = path.join(repoRoot, "zalo_history.db");

      mkdirSync(appData, { recursive: true });
      mkdirSync(path.dirname(desktopEntry), { recursive: true });
      mkdirSync(repoRoot, { recursive: true });
      writeFileSync(path.join(appData, "session.json"), "{}");
      writeFileSync(desktopEntry, "[Desktop Entry]");
      writeFileSync(keepFile, "[workspace]");
      writeFileSync(legacyDb, "sqlite");

      const targets = [
        ...resolveClearTargets({ platform: "linux", env: {}, homeDir, repoRoot }),
        homeDir,
        repoRoot,
      ];

      const dry = clearData(targets, { dryRun: true, homeDir, repoRoot });
      expect(dry.removed).toEqual([appData, legacyDb]);
      expect(existsSync(appData)).toBe(true);
      expect(existsSync(legacyDb)).toBe(true);

      const real = clearData(targets, { dryRun: false, homeDir, repoRoot });
      expect(real.removed).toEqual([appData, legacyDb]);
      expect(existsSync(appData)).toBe(false);
      expect(existsSync(legacyDb)).toBe(false);
      expect(existsSync(desktopEntry)).toBe(true);
      expect(existsSync(keepFile)).toBe(true);
      expect(existsSync(homeDir)).toBe(true);
      expect(existsSync(repoRoot)).toBe(true);
    } finally {
      rmSync(tmpRoot, { recursive: true, force: true });
    }
  });
});
