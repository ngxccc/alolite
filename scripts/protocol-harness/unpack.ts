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
  existsSync,
  mkdirSync,
  mkdtempSync,
  openSync,
  readdirSync,
  readSync,
  rmSync,
  statSync,
  writeFileSync,
} from "node:fs";
import { basename, extname, isAbsolute, join, normalize, relative, resolve } from "node:path";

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
