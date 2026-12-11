#!/usr/bin/env bun
import { spawn } from "node:child_process";
import { existsSync, mkdtempSync, readdirSync, readFileSync, rmSync } from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";

interface ProcMem {
  readonly pid: number;
  readonly comm: string;
  readonly rss_mib: number;
  readonly pss_mib: number;
  readonly uss_mib: number;
  readonly anon_mib: number;
  readonly files_mib: number;
  readonly peak_rss_mib: number;
  readonly threads: number;
}

interface MappingEntry {
  readonly name: string;
  readonly pss_mib: number;
  readonly anon_mib: number;
}

interface DesktopRunSample {
  readonly api_ready_ms: number;
  readonly webkit_ready_ms: number;
  readonly total_rss_mib: number;
  readonly total_pss_mib: number;
  readonly total_uss_mib: number;
  readonly total_anon_mib: number;
  readonly processes: readonly ProcMem[];
  readonly top_mappings: readonly MappingEntry[];
}

function round1(value: number): number {
  return Math.round(value * 10) / 10;
}

function round3(value: number): number {
  return Math.round(value * 1000) / 1000;
}

function percentile(sorted: readonly number[], p: number): number {
  if (sorted.length === 0) return 0;
  const idx = Math.floor(((sorted.length - 1) * p) / 100);
  return sorted[idx] ?? 0;
}

function resolveBinary(repoRoot: string, explicitPath?: string): { path: string; profile: string } {
  if (explicitPath) {
    return { path: path.resolve(explicitPath), profile: "custom" };
  }
  const releaseBin = path.join(repoRoot, "target/release/alolite-desktop");
  if (existsSync(releaseBin)) {
    return { path: releaseBin, profile: "release" };
  }
  const debugBin = path.join(repoRoot, "target/debug/alolite-desktop");
  if (existsSync(debugBin)) {
    return { path: debugBin, profile: "debug" };
  }
  throw new Error(
    "alolite-desktop binary not found (run 'cargo build --release --bin alolite-desktop' first)",
  );
}

async function allocateFreePort(): Promise<number> {
  return new Promise((resolve, reject) => {
    const server = net.createServer();
    server.unref();
    server.on("error", reject);
    server.listen(0, "127.0.0.1", () => {
      const addr = server.address();
      if (!addr || typeof addr === "string") {
        server.close(() => reject(new Error("failed to allocate TCP port")));
        return;
      }
      const { port } = addr;
      server.close(() => resolve(port));
    });
  });
}

function readProcessTree(rootPid: number): ProcMem[] {
  const childrenMap = new Map<number, number[]>();
  const commMap = new Map<number, string>();

  for (const entry of readdirSync("/proc")) {
    if (!/^\d+$/.test(entry)) continue;
    const pid = Number.parseInt(entry, 10);
    try {
      const stat = readFileSync(`/proc/${pid}/stat`, "utf8");
      const closeParen = stat.lastIndexOf(")");
      if (closeParen === -1) continue;
      const openParen = stat.indexOf("(");
      const comm = openParen >= 0 ? stat.slice(openParen + 1, closeParen) : "unknown";
      const rest = stat
        .slice(closeParen + 2)
        .trim()
        .split(/\s+/);
      const ppid = Number.parseInt(rest[1] ?? "0", 10);
      commMap.set(pid, comm);
      const siblings = childrenMap.get(ppid) ?? [];
      siblings.push(pid);
      childrenMap.set(ppid, siblings);
    } catch {
      // Process may exit concurrently while scanning /proc.
    }
  }

  const queue = [rootPid];
  const seen = new Set<number>();
  const out: ProcMem[] = [];
  while (queue.length > 0) {
    const pid = queue.shift();
    if (pid === undefined || seen.has(pid)) continue;
    seen.add(pid);
    for (const child of childrenMap.get(pid) ?? []) {
      queue.push(child);
    }
    try {
      const rollup = readFileSync(`/proc/${pid}/smaps_rollup`, "utf8");
      let rssKb = 0;
      let pssKb = 0;
      let privCleanKb = 0;
      let privDirtyKb = 0;
      let anonKb = 0;
      for (const line of rollup.split("\n")) {
        if (line.startsWith("Rss:")) rssKb = Number.parseInt(line.split(/\s+/)[1] ?? "0", 10);
        else if (line.startsWith("Pss:")) pssKb = Number.parseInt(line.split(/\s+/)[1] ?? "0", 10);
        else if (line.startsWith("Private_Clean:"))
          privCleanKb = Number.parseInt(line.split(/\s+/)[1] ?? "0", 10);
        else if (line.startsWith("Private_Dirty:"))
          privDirtyKb = Number.parseInt(line.split(/\s+/)[1] ?? "0", 10);
        else if (line.startsWith("Anonymous:"))
          anonKb = Number.parseInt(line.split(/\s+/)[1] ?? "0", 10);
      }
      let filesKb = 0;
      let peakRssKb = rssKb;
      let threads = 1;
      try {
        const status = readFileSync(`/proc/${pid}/status`, "utf8");
        for (const line of status.split("\n")) {
          if (line.startsWith("RssFile:"))
            filesKb = Number.parseInt(line.split(/\s+/)[1] ?? "0", 10);
          else if (line.startsWith("VmHWM:"))
            peakRssKb = Number.parseInt(line.split(/\s+/)[1] ?? "0", 10);
          else if (line.startsWith("Threads:"))
            threads = Number.parseInt(line.split(/\s+/)[1] ?? "1", 10);
        }
      } catch {
        // Ignore transient /proc/<pid>/status read errors.
      }
      out.push({
        pid,
        comm: commMap.get(pid) ?? "unknown",
        rss_mib: round1(rssKb / 1024),
        pss_mib: round1(pssKb / 1024),
        uss_mib: round1((privCleanKb + privDirtyKb) / 1024),
        anon_mib: round1(anonKb / 1024),
        files_mib: round1(filesKb / 1024),
        peak_rss_mib: round1(peakRssKb / 1024),
        threads,
      });
    } catch {
      // Ignore processes whose smaps_rollup disappeared on exit.
    }
  }
  return out;
}

function readTopSmapsMappings(pid: number, limit = 10): MappingEntry[] {
  try {
    const raw = readFileSync(`/proc/${pid}/smaps`, "utf8");
    const totals = new Map<string, { pssKb: number; anonKb: number }>();
    let currentName = "[anon]";
    for (const line of raw.split("\n")) {
      if (/^[0-9a-f]+-[0-9a-f]+\s/.test(line)) {
        const parts = line.trim().split(/\s+/);
        currentName = parts.length >= 6 ? parts.slice(5).join(" ") : "[anon]";
      } else if (line.startsWith("Pss:")) {
        const kb = Number.parseInt(line.split(/\s+/)[1] ?? "0", 10);
        const cur = totals.get(currentName) ?? { pssKb: 0, anonKb: 0 };
        cur.pssKb += kb;
        totals.set(currentName, cur);
      } else if (line.startsWith("Anonymous:")) {
        const kb = Number.parseInt(line.split(/\s+/)[1] ?? "0", 10);
        const cur = totals.get(currentName) ?? { pssKb: 0, anonKb: 0 };
        cur.anonKb += kb;
        totals.set(currentName, cur);
      }
    }
    return [...totals.entries()]
      .map(([name, v]) => ({
        name,
        pss_mib: round1(v.pssKb / 1024),
        anon_mib: round1(v.anonKb / 1024),
      }))
      .toSorted((a, b) => b.pss_mib - a.pss_mib)
      .slice(0, limit);
  } catch {
    return [];
  }
}

async function waitForHttpPort(port: number, deadlineMs: number): Promise<boolean> {
  while (performance.now() < deadlineMs) {
    try {
      await fetch(`http://127.0.0.1:${port}/api/v1/status`, {
        signal: AbortSignal.timeout(300),
      });
      return true;
    } catch {
      await Bun.sleep(40);
    }
  }
  return false;
}

async function runSingleSample(binPath: string): Promise<DesktopRunSample> {
  const dataDir = mkdtempSync(path.join(os.tmpdir(), "alolite-bench-desktop-"));
  const apiPort = await allocateFreePort();
  const started = performance.now();
  const child = spawn(binPath, ["--data-dir", dataDir, "--api-port", String(apiPort)], {
    stdio: "ignore",
    detached: true,
    env: {
      ...process.env,
      ALOLITE_API_PORT: String(apiPort),
    },
  });

  const rootPid = child.pid;
  if (!rootPid) {
    rmSync(dataDir, { recursive: true, force: true });
    throw new Error("failed to spawn alolite-desktop");
  }

  try {
    const deadline = started + 20_000;
    const apiOk = await waitForHttpPort(apiPort, deadline);
    if (!apiOk) {
      throw new Error(`alolite-desktop HTTP API on port ${apiPort} did not respond within 20s`);
    }
    const apiReadyMs = performance.now() - started;

    let webkitReadyMs = apiReadyMs;
    while (performance.now() < deadline) {
      const tree = readProcessTree(rootPid);
      if (tree.some((p) => p.comm.includes("WebKitWeb"))) {
        webkitReadyMs = performance.now() - started;
        break;
      }
      await Bun.sleep(50);
    }

    // Allow WebKitGTK initial render + font/bundle hydration to settle before sampling PSS.
    await Bun.sleep(1500);
    const processes = readProcessTree(rootPid).toSorted((a, b) => b.pss_mib - a.pss_mib);
    let totalRss = 0;
    let totalPss = 0;
    let totalUss = 0;
    let totalAnon = 0;
    for (const p of processes) {
      totalRss += p.rss_mib;
      totalPss += p.pss_mib;
      totalUss += p.uss_mib;
      totalAnon += p.anon_mib;
    }
    const topMappings = readTopSmapsMappings(rootPid, 10);

    return {
      api_ready_ms: round3(apiReadyMs),
      webkit_ready_ms: round3(webkitReadyMs),
      total_rss_mib: round1(totalRss),
      total_pss_mib: round1(totalPss),
      total_uss_mib: round1(totalUss),
      total_anon_mib: round1(totalAnon),
      processes,
      top_mappings: topMappings,
    };
  } finally {
    try {
      process.kill(-rootPid, "SIGTERM");
    } catch {
      try {
        child.kill("SIGTERM");
      } catch {
        // Process already terminated.
      }
    }
    await Bun.sleep(300);
    try {
      process.kill(-rootPid, "SIGKILL");
    } catch {
      // Already exited cleanly.
    }
    rmSync(dataDir, { recursive: true, force: true });
  }
}

function summarizeMetric(values: readonly number[]): {
  min: number;
  avg: number;
  p50: number;
  p95: number;
  p99: number;
} {
  const sorted = values.toSorted((a, b) => a - b);
  let sum = 0;
  for (const v of sorted) sum += v;
  return {
    min: round3(sorted[0] ?? 0),
    avg: round3(sum / Math.max(sorted.length, 1)),
    p50: round3(percentile(sorted, 50)),
    p95: round3(percentile(sorted, 95)),
    p99: round3(percentile(sorted, 99)),
  };
}

async function main(): Promise<void> {
  if (process.platform !== "linux") {
    throw new Error("bench-desktop-pss.ts requires Linux /proc/<pid>/smaps_rollup");
  }
  const args = process.argv.slice(2);
  let iterations = 3;
  let explicitBin: string | undefined;
  let jsonMode = false;
  for (let i = 0; i < args.length; i++) {
    const a = args[i];
    if (a === "--json") jsonMode = true;
    else if (a === "--iters" && args[i + 1])
      iterations = Math.max(1, Number.parseInt(args[++i]!, 10));
    else if (a === "--bin" && args[i + 1]) explicitBin = args[++i];
  }

  const repoRoot = path.resolve(import.meta.dir, "..");
  const bin = resolveBinary(repoRoot, explicitBin);
  const samples: DesktopRunSample[] = [];
  for (let i = 0; i < iterations; i++) {
    samples.push(await runSingleSample(bin.path));
  }

  const apiStats = summarizeMetric(samples.map((s) => s.api_ready_ms));
  const webkitStats = summarizeMetric(samples.map((s) => s.webkit_ready_ms));
  const pssStats = summarizeMetric(samples.map((s) => s.total_pss_mib));

  const payload = {
    os: process.platform,
    arch: process.arch,
    cpus: os.cpus().length,
    binary: bin.path,
    profile: bin.profile,
    iterations,
    api_ready_ms: apiStats,
    webkit_ready_ms: webkitStats,
    total_pss_mib: pssStats,
    total_uss_mib: summarizeMetric(samples.map((s) => s.total_uss_mib)),
    last_processes: samples[samples.length - 1]?.processes ?? [],
    last_top_mappings: samples[samples.length - 1]?.top_mappings ?? [],
  };

  if (jsonMode) {
    process.stdout.write(`${JSON.stringify(payload, null, 2)}\n`);
    return;
  }

  const lines = [
    `Hardware/OS: os=${payload.os} arch=${payload.arch} cpus=${payload.cpus} profile=${bin.profile} bin=${bin.path}`,
    `task                      iters   min_ms   avg_ms   p50_ms   p95_ms   p99_ms`,
    `${"desktop_api_ready".padEnd(25)} ${String(iterations).padStart(5)} ${apiStats.min.toFixed(1).padStart(8)} ${apiStats.avg.toFixed(1).padStart(8)} ${apiStats.p50.toFixed(1).padStart(8)} ${apiStats.p95.toFixed(1).padStart(8)} ${apiStats.p99.toFixed(1).padStart(8)}`,
    `${"desktop_webkit_ready".padEnd(25)} ${String(iterations).padStart(5)} ${webkitStats.min.toFixed(1).padStart(8)} ${webkitStats.avg.toFixed(1).padStart(8)} ${webkitStats.p50.toFixed(1).padStart(8)} ${webkitStats.p95.toFixed(1).padStart(8)} ${webkitStats.p99.toFixed(1).padStart(8)}`,
    `Idle PSS (MiB, after 1.5s settle): min=${pssStats.min.toFixed(1)} avg=${pssStats.avg.toFixed(1)} p50=${pssStats.p50.toFixed(1)} p95=${pssStats.p95.toFixed(1)}`,
    "Last sample process breakdown:",
    ...payload.last_processes.map(
      (p) =>
        `  pid=${p.pid} comm=${p.comm.padEnd(18)} PSS=${p.pss_mib.toFixed(1).padStart(6)} MiB  USS=${p.uss_mib.toFixed(1).padStart(6)} MiB  RSS=${p.rss_mib.toFixed(1).padStart(6)} MiB  Peak=${p.peak_rss_mib.toFixed(1).padStart(6)} MiB  Anon=${p.anon_mib.toFixed(1).padStart(6)} MiB  Files=${p.files_mib.toFixed(1).padStart(6)} MiB  Thr=${p.threads}`,
    ),
    ...(payload.last_top_mappings.length > 0
      ? [
          "Top main-process /proc/<pid>/smaps mappings:",
          ...payload.last_top_mappings.map(
            (m) =>
              `  PSS=${m.pss_mib.toFixed(1).padStart(6)} MiB  Anon=${m.anon_mib.toFixed(1).padStart(6)} MiB  ${m.name}`,
          ),
        ]
      : []),
  ];
  process.stdout.write(`${lines.join("\n")}\n`);
}

await main();
