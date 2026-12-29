/**
 * Archive and Electron ASAR unpacker for static protocol analysis.
 *
 * Supports:
 *   - Already-unpacked directories (containing JS distribution bundles or `app.asar`)
 *   - Electron `.asar` archives (pure TypeScript pickle/header reader, no external CLI)
 *   - Installers and archives (`.exe`, `.dmg`, `.zip`, `.7z`, `.deb`, `.rpm`, `.AppImage`) via `7z`
 *   - Tarballs (`.tar`, `.tar.gz`, `.tgz`, `.tar.xz`, `.tar.zst`) via `tar`
 */
import { spawnSync } from "node:child_process";
import {
  closeSync,
  copyFileSync,
  createWriteStream,
  existsSync,
  mkdirSync,
  mkdtempSync,
  openSync,
  readdirSync,
  readSync,
  renameSync,
  rmSync,
  statSync,
  writeFileSync,
} from "node:fs";
import { basename, extname, isAbsolute, join, normalize, relative, resolve } from "node:path";
import { Readable } from "node:stream";
import { pipeline } from "node:stream/promises";

export interface AsarFileNode {
  size?: number;
  offset?: string;
  unpacked?: boolean;
  files?: Record<string, AsarFileNode>;
}

export interface AsarHeader {
  files: Record<string, AsarFileNode>;
}

export interface UnpackResult {
  /** Directory containing the extracted JS bundle tree. */
  appDir: string;
  /** True if the caller passed a directory that was already unpacked in place. */
  reusedExisting: boolean;
  /** Source kind detected for the input path. */
  sourceKind: "directory" | "asar" | "archive";
  /** Files extracted when unpacking an ASAR archive (0 if reused). */
  extractedFiles: number;
  /** Temporary directory created by unpacking, if any. */
  createdWorkDir?: string;
}

const ARCHIVE_EXTS = new Set([".exe", ".dmg", ".zip", ".7z", ".deb", ".rpm", ".appimage", ".msi"]);
const TAR_EXT_RE = /\.(?:tar|tar\.gz|tgz|tar\.xz|txz|tar\.bz2|tar\.zst)$/i;
const SKIP_DIRS = new Set(["node_modules", ".git", "__pycache__"]);

function assertInsideRoot(rootDir: string, targetPath: string): string {
  const absRoot = resolve(rootDir);
  const absTarget = resolve(targetPath);
  const rel = relative(absRoot, absTarget);
  if (rel.startsWith("..") || isAbsolute(rel)) {
    throw new Error(`Unsafe archive entry path outside target root: ${targetPath}`);
  }
  return absTarget;
}

/**
 * Parse an Electron ASAR Chromium pickle header and return the JSON tree and
 * absolute byte offset where concatenated file payloads begin.
 */
export function readAsarHeader(asarPath: string): { header: AsarHeader; dataOffset: number } {
  const fd = openSync(asarPath, "r");
  try {
    const prefix = Buffer.alloc(16);
    const bytesRead = readSync(fd, prefix, 0, 16, 0);
    if (bytesRead < 16) {
      throw new Error(`Invalid ASAR file (truncated header): ${asarPath}`);
    }
    const headerSize = prefix.readUInt32LE(4);
    const jsonLen = prefix.readUInt32LE(12);
    if (headerSize < 8 || jsonLen === 0 || jsonLen > headerSize) {
      throw new Error(`Invalid ASAR pickle header sizes: header=${headerSize} json=${jsonLen}`);
    }
    const jsonBuf = Buffer.alloc(jsonLen);
    const readJson = readSync(fd, jsonBuf, 0, jsonLen, 16);
    if (readJson < jsonLen) {
      throw new Error(`Truncated ASAR JSON header in ${asarPath}`);
    }
    const header = JSON.parse(jsonBuf.toString("utf8")) as AsarHeader;
    if (!header || typeof header.files !== "object") {
      throw new Error(`Malformed ASAR header tree in ${asarPath}`);
    }
    return { header, dataOffset: 8 + headerSize };
  } finally {
    closeSync(fd);
  }
}

export interface UnpackAsarOptions {
  /** Optional subdirectory filter (e.g. `["pc-dist", "main-dist", "package.json"]`). */
  includeTopLevel?: readonly string[];
}

/**
 * Unpack an Electron `app.asar` file into `outDir`.
 * Copies companion entries from `<asarPath>.unpacked/` when flagged `unpacked: true`.
 */
export function unpackAsar(
  asarPath: string,
  outDir: string,
  options: UnpackAsarOptions = {},
): number {
  const absAsar = resolve(asarPath);
  const absOut = resolve(outDir);
  const { header, dataOffset } = readAsarHeader(absAsar);
  const unpackedSibling = `${absAsar}.unpacked`;
  const includeSet = options.includeTopLevel ? new Set(options.includeTopLevel) : null;

  mkdirSync(absOut, { recursive: true });
  const fd = openSync(absAsar, "r");
  let count = 0;

  const extractNode = (node: AsarFileNode, relPath: string): void => {
    const safeOut = assertInsideRoot(absOut, join(absOut, normalize(relPath)));

    if (node.files && typeof node.files === "object") {
      mkdirSync(safeOut, { recursive: true });
      for (const [childName, childNode] of Object.entries(node.files)) {
        if (!childName || childName === "." || childName === ".." || childName.includes("/")) {
          throw new Error(`Unsafe ASAR directory entry name: ${childName}`);
        }
        extractNode(childNode, relPath ? join(relPath, childName) : childName);
      }
      return;
    }

    mkdirSync(join(safeOut, ".."), { recursive: true });
    if (node.unpacked) {
      const src = join(unpackedSibling, normalize(relPath));
      if (existsSync(src)) {
        copyFileSync(src, safeOut);
        count += 1;
      }
      return;
    }

    const size = node.size ?? 0;
    const relOffset = Number.parseInt(node.offset ?? "0", 10);
    if (!Number.isFinite(size) || size < 0 || !Number.isFinite(relOffset) || relOffset < 0) {
      return;
    }

    const buf = Buffer.allocUnsafe(size);
    let totalRead = 0;
    while (totalRead < size) {
      const n = readSync(fd, buf, totalRead, size - totalRead, dataOffset + relOffset + totalRead);
      if (n <= 0) break;
      totalRead += n;
    }
    writeFileSync(safeOut, totalRead === size ? buf : buf.subarray(0, totalRead));
    count += 1;
  };

  try {
    for (const [name, node] of Object.entries(header.files)) {
      if (includeSet && !includeSet.has(name)) continue;
      if (!name || name === "." || name === ".." || name.includes("/")) {
        throw new Error(`Unsafe ASAR top-level entry name: ${name}`);
      }
      extractNode(node, name);
    }
  } finally {
    closeSync(fd);
  }

  return count;
}

function findFileRecursive(
  rootDir: string,
  predicate: (path: string, name: string) => boolean,
  maxDepth = 6,
): string | null {
  const stack: Array<{ dir: string; depth: number }> = [{ dir: rootDir, depth: 0 }];
  while (stack.length > 0) {
    const current = stack.pop();
    if (!current) continue;
    let entries: string[];
    try {
      entries = readdirSync(current.dir);
    } catch {
      continue;
    }
    for (const name of entries) {
      if (SKIP_DIRS.has(name)) continue;
      const full = join(current.dir, name);
      let st;
      try {
        st = statSync(full);
      } catch {
        continue;
      }
      if (st.isFile() && predicate(full, name)) {
        return full;
      }
      if (st.isDirectory() && current.depth < maxDepth) {
        stack.push({ dir: full, depth: current.depth + 1 });
      }
    }
  }
  return null;
}

function findUnpackedAppDir(rootDir: string): string | null {
  if (existsSync(join(rootDir, "pc-dist")) || existsSync(join(rootDir, "main-dist"))) {
    return rootDir;
  }
  for (const candidate of [
    join(rootDir, "asar"),
    join(rootDir, "app"),
    join(rootDir, "resources", "app"),
    join(rootDir, "Contents", "Resources", "app"),
  ]) {
    if (existsSync(join(candidate, "pc-dist")) || existsSync(join(candidate, "main-dist"))) {
      return candidate;
    }
  }
  const pcDistDir = findFileRecursive(
    rootDir,
    (_full, name) => name.startsWith("compact-app-pc.") && name.endsWith(".js"),
    5,
  );
  if (pcDistDir) {
    const parent = resolve(pcDistDir, "..");
    return basename(parent) === "pc-dist" ? resolve(parent, "..") : parent;
  }
  return null;
}

function extractArchiveWithCli(archivePath: string, outDir: string): void {
  mkdirSync(outDir, { recursive: true });
  const isTar = TAR_EXT_RE.test(archivePath);
  if (isTar) {
    const res = spawnSync("tar", ["-xf", archivePath, "-C", outDir], {
      encoding: "utf8",
      stdio: ["ignore", "pipe", "pipe"],
    });
    if (res.status !== 0) {
      throw new Error(`tar extraction failed (${res.status}): ${res.stderr.trim()}`);
    }
    return;
  }

  const res = spawnSync("7z", ["x", "-y", `-o${outDir}`, archivePath], {
    encoding: "utf8",
    stdio: ["ignore", "pipe", "pipe"],
  });
  if (res.error) {
    throw new Error(`Failed to invoke 7z (is p7zip/7zip installed?): ${res.error.message}`);
  }
  // 7z exit code 1 is a non-fatal warning on some NSIS/DMG archives; check output exists.
  if (res.status !== 0 && res.status !== 1) {
    throw new Error(`7z extraction failed (${res.status}): ${(res.stderr || res.stdout).trim()}`);
  }
}

export interface PrepareInputOptions {
  inputPath: string;
  workDir?: string;
  /** Keep unpacking to JS distribution directories and `package.json` for speed. */
  jsOnly?: boolean;
}

function allocateWorkDir(explicitWorkDir: string | undefined, slug: string): string {
  if (explicitWorkDir) return resolve(explicitWorkDir);
  const baseRoot = join(process.cwd(), "temp");
  mkdirSync(baseRoot, { recursive: true });
  return mkdtempSync(join(baseRoot, `extracted-${slug}-`));
}

/**
 * Accept either an already-unpacked directory, an `.asar` file, or an
 * installer/archive binary, and resolve it to a directory with extracted JS bundles.
 */
export function prepareUnpackedApp(options: PrepareInputOptions): UnpackResult {
  const absInput = resolve(options.inputPath);
  if (!existsSync(absInput)) {
    throw new Error(`Input path does not exist: ${absInput}`);
  }
  const st = statSync(absInput);
  const topLevelFilter = options.jsOnly
    ? ["pc-dist", "main-dist", "package.json", "bootstrap.js"]
    : undefined;

  if (st.isDirectory()) {
    const directApp = findUnpackedAppDir(absInput);
    if (directApp) {
      return {
        appDir: directApp,
        reusedExisting: true,
        sourceKind: "directory",
        extractedFiles: 0,
      };
    }

    const nestedAsar = findFileRecursive(absInput, (_full, name) => name === "app.asar", 6);
    if (!nestedAsar) {
      // Fall back to scanning whatever JS files live in the provided directory.
      return {
        appDir: absInput,
        reusedExisting: true,
        sourceKind: "directory",
        extractedFiles: 0,
      };
    }

    const workDir = allocateWorkDir(
      options.workDir,
      basename(absInput).replace(/[^a-zA-Z0-9._-]+/g, "_"),
    );
    const asarOut = join(workDir, "asar");
    const count = unpackAsar(nestedAsar, asarOut, { includeTopLevel: topLevelFilter });
    return {
      appDir: asarOut,
      reusedExisting: false,
      sourceKind: "asar",
      extractedFiles: count,
      createdWorkDir: workDir,
    };
  }

  const lower = absInput.toLowerCase();
  const baseSlug = basename(absInput).replace(/[^a-zA-Z0-9._-]+/g, "_");
  const workDir = allocateWorkDir(options.workDir, baseSlug);

  if (lower.endsWith(".asar")) {
    const asarOut = join(workDir, "asar");
    const count = unpackAsar(absInput, asarOut, { includeTopLevel: topLevelFilter });
    return {
      appDir: asarOut,
      reusedExisting: false,
      sourceKind: "asar",
      extractedFiles: count,
      createdWorkDir: workDir,
    };
  }

  const ext = extname(lower);
  if (!ARCHIVE_EXTS.has(ext) && !TAR_EXT_RE.test(lower)) {
    throw new Error(`Unsupported input binary/archive type: ${absInput}`);
  }

  const rawOut = join(workDir, "archive");
  extractArchiveWithCli(absInput, rawOut);

  // Some installers (e.g. NSIS) wrap app files inside an inner `.7z` payload.
  let nestedAsar = findFileRecursive(rawOut, (_full, name) => name === "app.asar", 6);
  if (!nestedAsar) {
    const innerArchive = findFileRecursive(
      rawOut,
      (_full, name) => /^app-\d+\.7z$/i.test(name) || name.toLowerCase().endsWith(".nupkg"),
      4,
    );
    if (innerArchive) {
      const innerOut = join(workDir, "inner");
      extractArchiveWithCli(innerArchive, innerOut);
      nestedAsar = findFileRecursive(innerOut, (_full, name) => name === "app.asar", 6);
    }
  }

  if (nestedAsar) {
    const asarOut = join(workDir, "asar");
    const count = unpackAsar(nestedAsar, asarOut, { includeTopLevel: topLevelFilter });
    return {
      appDir: asarOut,
      reusedExisting: false,
      sourceKind: "archive",
      extractedFiles: count,
      createdWorkDir: workDir,
    };
  }

  const extractedApp = findUnpackedAppDir(rawOut);
  return {
    appDir: extractedApp ?? rawOut,
    reusedExisting: false,
    sourceKind: "archive",
    extractedFiles: 0,
    createdWorkDir: workDir,
  };
}

export function cleanupWorkDir(workDir: string | undefined): void {
  if (!workDir) return;
  if (existsSync(workDir)) {
    rmSync(workDir, { recursive: true, force: true });
  }
}

export type LatestPlatform = "win-x64" | "win-x86" | "mac-arm64" | "mac-legacy";

interface PlatformSpec {
  query: string;
  userAgent: string;
}

const DOWNLOAD_ENDPOINT = "https://zalo.me/download/zalo-pc";
const ALLOWED_DOWNLOAD_HOST_SUFFIXES = [".zadn.vn", ".zalo.me", ".zaloapp.com"] as const;
const PLATFORM_SPECS: Record<LatestPlatform, PlatformSpec> = {
  "win-x64": {
    query: "utm=90000&client_type=windows&os_version=10.0&arch=x64",
    userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64)",
  },
  "win-x86": {
    query: "utm=90000&client_type=windows&os_version=10.0&arch=x86",
    userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64)",
  },
  "mac-arm64": {
    query: "utm=90000&client_type=mac&os_version=14.5.0&arch=arm64",
    userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)",
  },
  "mac-legacy": {
    query: "utm=90000&client_type=mac&os_version=11",
    userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)",
  },
};

export interface LatestInstallerInfo {
  platform: LatestPlatform;
  version: string;
  filename: string;
  url: string;
}

export function assertAllowedDownloadUrl(rawUrl: string): URL {
  const parsed = new URL(rawUrl);
  if (parsed.protocol !== "https:") {
    throw new Error(`Refusing non-HTTPS download URL: ${rawUrl}`);
  }
  const host = parsed.hostname.toLowerCase();
  const allowed =
    host === "zalo.me" || ALLOWED_DOWNLOAD_HOST_SUFFIXES.some((suffix) => host.endsWith(suffix));
  if (!allowed) {
    throw new Error(`Refusing untrusted download host: ${host}`);
  }
  return parsed;
}

export function extractVersionFromFilename(filename: string): string {
  return filename
    .replace(/^ZaloSetup-/i, "")
    .replace(/^(?:x64|x86|universal|arm64)-/i, "")
    .replace(/\.(?:exe|dmg|zip|7z|tar\.gz)$/i, "");
}

function sanitizeInstallerFilename(rawUrl: string): string {
  const parsed = new URL(rawUrl);
  const rawName = basename(decodeURIComponent(parsed.pathname));
  const safe = rawName.replace(/[^A-Za-z0-9._-]+/g, "_");
  if (!safe || safe === "." || safe === ".." || safe.toLowerCase() === "zalo-pc") {
    throw new Error(`Failed to resolve installer filename from: ${rawUrl}`);
  }
  return safe;
}

export async function resolveLatestInstaller(
  platform: LatestPlatform = "win-x64",
): Promise<LatestInstallerInfo> {
  const spec = PLATFORM_SPECS[platform];
  const dynamicUrl = `${DOWNLOAD_ENDPOINT}?${spec.query}`;
  const res = await fetch(dynamicUrl, {
    method: "HEAD",
    redirect: "follow",
    headers: { "User-Agent": spec.userAgent },
  });
  if (!res.ok) {
    throw new Error(`Failed to resolve latest installer (${res.status} ${res.statusText})`);
  }
  const finalUrl = assertAllowedDownloadUrl(res.url).toString();
  const filename = sanitizeInstallerFilename(finalUrl);
  const version = extractVersionFromFilename(filename);
  return { platform, version, filename, url: finalUrl };
}

export async function downloadLatestInstaller(options: {
  platform?: LatestPlatform;
  outDir?: string;
  force?: boolean;
}): Promise<LatestInstallerInfo & { installerPath: string; targetDir: string; cached: boolean }> {
  const platform = options.platform ?? "win-x64";
  const info = await resolveLatestInstaller(platform);
  const targetDir = resolve(options.outDir ?? join(process.cwd(), "temp", `zalo-${info.version}`));
  mkdirSync(targetDir, { recursive: true });

  const installerPath = assertInsideRoot(targetDir, join(targetDir, info.filename));
  if (!options.force && existsSync(installerPath)) {
    return { ...info, installerPath, targetDir, cached: true };
  }

  const spec = PLATFORM_SPECS[platform];
  const res = await fetch(info.url, {
    method: "GET",
    redirect: "follow",
    headers: { "User-Agent": spec.userAgent },
  });
  if (!res.ok || !res.body) {
    throw new Error(`Download failed (${res.status} ${res.statusText}) for ${info.url}`);
  }
  assertAllowedDownloadUrl(res.url);

  const partPath = `${installerPath}.part`;
  try {
    const nodeReadable = Readable.fromWeb(res.body as Parameters<typeof Readable.fromWeb>[0]);
    await pipeline(nodeReadable, createWriteStream(partPath));
    renameSync(partPath, installerPath);
  } catch (err) {
    if (existsSync(partPath)) rmSync(partPath, { force: true });
    throw err;
  }

  return { ...info, installerPath, targetDir, cached: false };
}

export interface UnpackCliOptions {
  input: string;
  latest: boolean;
  check: boolean;
  force: boolean;
  platform: LatestPlatform;
  workDir: string;
  jsOnly: boolean;
  help: boolean;
}

export function parseUnpackCli(argv: readonly string[]): UnpackCliOptions {
  const opts: UnpackCliOptions = {
    input: "",
    latest: false,
    check: false,
    force: false,
    platform: "win-x64",
    workDir: "",
    jsOnly: false,
    help: false,
  };

  for (let i = 0; i < argv.length; i += 1) {
    const a = argv[i] ?? "";
    if (a === "--latest") opts.latest = true;
    else if (a === "--check") opts.check = true;
    else if (a === "--force") opts.force = true;
    else if (a === "--js-only") opts.jsOnly = true;
    else if (a === "--help" || a === "-h") opts.help = true;
    else if ((a === "--input" || a === "-i") && argv[i + 1]) opts.input = argv[++i] ?? "";
    else if ((a === "--work-dir" || a === "--out" || a === "-o") && argv[i + 1]) {
      opts.workDir = argv[++i] ?? "";
    } else if (a === "--platform" && argv[i + 1]) {
      const p = (argv[++i] ?? "").toLowerCase();
      if (p in PLATFORM_SPECS) {
        opts.platform = p as LatestPlatform;
      } else {
        throw new Error(
          `Unknown platform '${p}'. Expected one of: ${Object.keys(PLATFORM_SPECS).join(", ")}`,
        );
      }
    } else if (!a.startsWith("-") && !opts.input) {
      if (a.toLowerCase() === "latest") opts.latest = true;
      else opts.input = a;
    } else {
      throw new Error(`Unknown option: ${a}`);
    }
  }

  return opts;
}

function printUnpackUsage(): void {
  console.log(
    [
      "Usage:",
      "  bun run harness:unpack -- <installer|app.asar|dir> [options]",
      "  bun run harness:unpack -- --latest [options]",
      "  bun run harness:unpack -- latest [options]",
      "",
      "Options:",
      "  -i, --input <path>      Local installer, archive, .asar file, or directory",
      "  --latest                Download the latest upstream desktop installer before unpacking",
      "  --check                 With --latest, print resolved version and URL without downloading",
      "  --force                 Re-download and re-extract even if cached output exists",
      "  --platform <name>       win-x64 (default), win-x86, mac-arm64, mac-legacy",
      "  -o, --out <dir>         Target directory (defaults to temp/zalo-<version> for --latest)",
      "  --work-dir <dir>        Alias for --out",
      "  --js-only               Extract only JS distribution directories and package.json",
      "  -h, --help              Show this help",
    ].join("\n"),
  );
}

if (import.meta.main) {
  (async () => {
    let opts: UnpackCliOptions;
    try {
      opts = parseUnpackCli(process.argv.slice(2));
    } catch (err) {
      console.error(err instanceof Error ? err.message : String(err));
      printUnpackUsage();
      process.exit(2);
    }

    if (opts.help || (!opts.latest && !opts.input)) {
      printUnpackUsage();
      process.exit(opts.help ? 0 : 2);
    }

    let inputPath = opts.input;
    let workDir = opts.workDir || undefined;

    if (opts.latest) {
      if (opts.check) {
        const info = await resolveLatestInstaller(opts.platform);
        console.log(JSON.stringify(info, null, 2));
        return;
      }
      const downloaded = await downloadLatestInstaller({
        platform: opts.platform,
        outDir: workDir,
        force: opts.force,
      });
      inputPath = downloaded.installerPath;
      workDir = join(downloaded.targetDir, "work");
      if (opts.force && existsSync(workDir)) {
        rmSync(workDir, { recursive: true, force: true });
      }
      console.error(
        downloaded.cached
          ? `Using cached installer: ${downloaded.installerPath} (v${downloaded.version})`
          : `Downloaded installer: ${downloaded.installerPath} (v${downloaded.version})`,
      );
    }

    const result = prepareUnpackedApp({
      inputPath,
      workDir,
      jsOnly: opts.jsOnly,
    });
    console.log(JSON.stringify(result, null, 2));
  })().catch((err: unknown) => {
    console.error(err instanceof Error ? err.message : String(err));
    process.exit(1);
  });
}
