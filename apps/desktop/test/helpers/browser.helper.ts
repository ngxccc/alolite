import { existsSync } from "node:fs";
import os from "node:os";
import path from "node:path";

export interface E2ePage {
  goto: (url: string, opts?: Record<string, unknown>) => Promise<unknown>;
  evaluate: <T, A = void>(fn: (arg: A) => Promise<T> | T, arg?: A) => Promise<T>;
  addInitScript: (script: string | (() => void)) => Promise<void>;
  waitForSelector: (selector: string, opts?: Record<string, unknown>) => Promise<unknown>;
  waitForFunction: <A = void>(
    fn: (arg: A) => unknown,
    arg?: A,
    opts?: Record<string, unknown>,
  ) => Promise<unknown>;
  click: (selector: string) => Promise<void>;
  keyboard: {
    press: (key: string) => Promise<void>;
    type: (text: string) => Promise<void>;
  };
  close: () => Promise<void>;
}

export interface E2eBrowser {
  newPage: () => Promise<E2ePage>;
  close: () => Promise<void>;
}

interface PlaywrightModule {
  chromium: {
    launch: (opts?: Record<string, unknown>) => Promise<E2eBrowser>;
  };
}

export function isHeadedMode(): boolean {
  return process.env.HEADED === "1" || process.env.HEADED === "true";
}

export function findLocalBrowserExecutable(): string | undefined {
  const envPath = process.env.CHROME_PATH ?? process.env.BROWSER_PATH;
  if (envPath && existsSync(envPath)) {
    return envPath;
  }

  const candidates =
    process.platform === "win32"
      ? [
          "C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe",
          "C:\\Program Files\\Microsoft\\Edge\\Application\\msedge.exe",
          "C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe",
        ]
      : process.platform === "darwin"
        ? [
            "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
            "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
          ]
        : [
            "/usr/bin/google-chrome",
            "/usr/bin/google-chrome-stable",
            "/usr/bin/chromium",
            "/usr/bin/chromium-browser",
            "/usr/bin/microsoft-edge",
            "/usr/bin/microsoft-edge-stable",
            "/usr/bin/brave-browser",
          ];

  const found = candidates.find((candidate) => existsSync(candidate));
  if (found) {
    return found;
  }

  for (const bin of [
    "google-chrome",
    "google-chrome-stable",
    "chromium",
    "chromium-browser",
    "microsoft-edge",
    "brave-browser",
  ]) {
    const resolved = Bun.which(bin);
    if (resolved) {
      return resolved;
    }
  }
  return undefined;
}

export async function loadPlaywright(): Promise<PlaywrightModule> {
  const globalModuleRoots = [
    ...(process.env.BUN_INSTALL
      ? [path.join(process.env.BUN_INSTALL, "install", "global", "node_modules")]
      : []),
    path.join(os.homedir(), ".bun", "install", "global", "node_modules"),
  ];
  const specifiers: readonly string[] = [
    "playwright-core",
    "playwright",
    ...globalModuleRoots.flatMap((root) => [
      path.join(root, "playwright-core", "index.mjs"),
      path.join(root, "playwright-core", "index.js"),
      path.join(root, "playwright", "index.mjs"),
      path.join(root, "playwright", "index.js"),
    ]),
  ];

  for (const specifier of specifiers) {
    try {
      const mod: unknown = await import(specifier);
      if (mod && typeof mod === "object" && "chromium" in mod) {
        return mod as PlaywrightModule;
      }
    } catch {
      // Try next candidate
    }
  }

  throw new Error(
    "Neither `playwright-core` nor `playwright` is installed. Install once with `bun add -g playwright-core` (lightweight, uses your system Chrome/Edge without downloading a browser) and re-run `bun run test:e2e`.",
  );
}

export async function launchE2eBrowser(): Promise<E2eBrowser> {
  const playwright = await loadPlaywright();
  const headed = isHeadedMode();
  const executablePath = findLocalBrowserExecutable();
  const ciArgs = process.env.CI === "true" ? ["--no-sandbox", "--disable-dev-shm-usage"] : [];
  return playwright.chromium.launch({
    headless: !headed,
    ...(executablePath ? { executablePath } : {}),
    args: headed
      ? ["--enable-webgl", ...ciArgs]
      : ["--enable-webgl", "--enable-unsafe-swiftshader", ...ciArgs],
  });
}
