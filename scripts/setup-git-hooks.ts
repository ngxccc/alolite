#!/usr/bin/env bun
import { chmodSync, existsSync, readdirSync } from "node:fs";
import path from "node:path";

const REPO_ROOT = path.resolve(import.meta.dir, "..");
const HOOKS_DIR = path.join(REPO_ROOT, ".githooks");

if (!existsSync(path.join(REPO_ROOT, ".git")) || !existsSync(HOOKS_DIR)) {
  process.exit(0);
}

const proc = Bun.spawnSync({
  cmd: ["git", "config", "core.hooksPath", ".githooks"],
  cwd: REPO_ROOT,
  stdout: "inherit",
  stderr: "inherit",
});

if (proc.exitCode !== 0) {
  process.exit(proc.exitCode);
}

if (process.platform !== "win32") {
  for (const entry of readdirSync(HOOKS_DIR, { withFileTypes: true })) {
    if (entry.isFile()) {
      chmodSync(path.join(HOOKS_DIR, entry.name), 0o755);
    }
  }
}
