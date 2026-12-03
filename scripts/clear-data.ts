#!/usr/bin/env bun
import { existsSync, rmSync } from "node:fs";
import os from "node:os";
import path from "node:path";

export const TAURI_IDENTIFIER = "io.github.ngxccc.alolite";

export const LEGACY_ROOT_ENTRIES = [
  "accounts",
  "session.json",
  "device.json",
  "app_settings.json",
  "autoreply_rules.json",
  "custom_stickers.json",
  "threads_cache.json",
  "zalo_history.db",
  "zalo_history.db-wal",
  "zalo_history.db-shm",
  "stickers_cache",
  "dump",
  "qr.png",
  "crash.log",
  "call-debug.log",
  "alolite.log",
  "alolite.log.1",
  "sync_v2_message.bin",
  "sync_v2_session.bin",
  "sync_v2_keys.json",
] as const;

export interface ClearDataArgs {
  dryRun: boolean;
  dataDir?: string;
  help: boolean;
}

export interface ResolveTargetsOptions {
  platform: NodeJS.Platform;
  env: Record<string, string | undefined>;
  homeDir: string;
  repoRoot: string;
  dataDir?: string;
}

export interface ClearDataOptions {
  dryRun: boolean;
  homeDir: string;
  repoRoot: string;
}

export interface ClearDataResult {
  removed: string[];
  skipped: string[];
}

export function parseArgs(argv: string[]): ClearDataArgs {
  let dryRun = false;
  let dataDir: string | undefined;
  let help = false;

  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === "--dry-run") {
      dryRun = true;
    } else if (arg === "-h" || arg === "--help") {
      help = true;
    } else if (arg === "--data-dir") {
      const next = argv[i + 1];
      if (!next || next.startsWith("-")) {
        throw new Error("--data-dir requires a non-empty path");
      }
      dataDir = next;
      i += 1;
    } else if (arg.startsWith("--data-dir=")) {
      const val = arg.slice("--data-dir=".length);
      if (!val) {
        throw new Error("--data-dir requires a non-empty path");
      }
      dataDir = val;
    } else {
      throw new Error(`Unknown option: ${arg}`);
    }
  }

  return { dryRun, dataDir, help };
}

function isSafeTarget(target: string, homeDir: string, repoRoot: string): boolean {
  if (!target.trim()) return false;
  const resolved = path.resolve(target);
  if (path.parse(resolved).root === resolved) return false;
  if (homeDir && resolved === path.resolve(homeDir)) return false;
  if (repoRoot && resolved === path.resolve(repoRoot)) return false;
  return true;
}

export function resolveClearTargets(options: ResolveTargetsOptions): string[] {
  const { platform, env, homeDir, repoRoot, dataDir } = options;
  const rawTargets: string[] = [];

  if (dataDir) {
    const resolved = path.isAbsolute(dataDir) ? dataDir : path.resolve(repoRoot, dataDir);
    rawTargets.push(resolved);
  } else {
    if (platform === "linux") {
      const dataBase =
        env.XDG_DATA_HOME?.trim() || (homeDir ? path.join(homeDir, ".local", "share") : "");
      const cacheBase = env.XDG_CACHE_HOME?.trim() || (homeDir ? path.join(homeDir, ".cache") : "");
      if (dataBase) {
        rawTargets.push(path.join(dataBase, "alolite"), path.join(dataBase, TAURI_IDENTIFIER));
      }
      if (cacheBase) {
        rawTargets.push(path.join(cacheBase, TAURI_IDENTIFIER));
      }
    } else if (platform === "darwin") {
      if (homeDir) {
        rawTargets.push(
          path.join(homeDir, "Library", "Application Support", "alolite"),
          path.join(homeDir, "Library", "Application Support", TAURI_IDENTIFIER),
          path.join(homeDir, "Library", "Caches", TAURI_IDENTIFIER),
        );
      }
    } else if (platform === "win32") {
      const base = env.LOCALAPPDATA?.trim() || env.APPDATA?.trim() || "";
      if (base) {
        rawTargets.push(path.join(base, "alolite"), path.join(base, TAURI_IDENTIFIER));
      }
    }

    for (const entry of LEGACY_ROOT_ENTRIES) {
      rawTargets.push(path.join(repoRoot, entry));
    }
  }

  const seen = new Set<string>();
  const out: string[] = [];
  for (const candidate of rawTargets) {
    const normalized = path.resolve(candidate);
    if (!isSafeTarget(normalized, homeDir, repoRoot) || seen.has(normalized)) {
      continue;
    }
    seen.add(normalized);
    out.push(normalized);
  }
  return out;
}

export function clearData(targets: string[], options: ClearDataOptions): ClearDataResult {
  const removed: string[] = [];
  const skipped: string[] = [];

  for (const target of targets) {
    if (!isSafeTarget(target, options.homeDir, options.repoRoot)) {
      skipped.push(target);
      continue;
    }
    if (!existsSync(target)) {
      skipped.push(target);
      continue;
    }
    if (!options.dryRun) {
      rmSync(target, { recursive: true, force: true });
    }
    removed.push(target);
  }

  return { removed, skipped };
}

function printUsage(): void {
  console.log(
    "Usage: bun run clear:data [--dry-run] [--data-dir <path>]\n" +
      "\n" +
      "Removes local AloLite session, SQLite history, caches, WebView storage, and legacy repo-root data.\n",
  );
}

if (import.meta.main) {
  let args: ClearDataArgs;
  try {
    args = parseArgs(process.argv.slice(2));
  } catch (err) {
    console.error(err instanceof Error ? err.message : String(err));
    printUsage();
    process.exit(1);
  }

  if (args.help) {
    printUsage();
    process.exit(0);
  }

  const repoRoot = path.resolve(import.meta.dir, "..");
  const homeDir = os.homedir();
  const targets = resolveClearTargets({
    platform: process.platform,
    env: process.env,
    homeDir,
    repoRoot,
    dataDir: args.dataDir,
  });

  const { removed } = clearData(targets, {
    dryRun: args.dryRun,
    homeDir,
    repoRoot,
  });

  if (removed.length === 0) {
    console.log("No AloLite local data found.");
  } else {
    for (const p of removed) {
      console.log(args.dryRun ? `[dry-run] would remove ${p}` : `removed ${p}`);
    }
  }
}
