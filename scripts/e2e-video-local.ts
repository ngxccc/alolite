#!/usr/bin/env bun
/**
 * Local Real-Browser E2E test for AloLite's WebGL2 YUV shader + WebCodecs H.264 pipeline.
 *
 * Runs against a real Chromium browser via Playwright (using locally installed Playwright
 * or `bunx playwright`) and Vite dev server to verify:
 * 1. 16-byte LE binary wire parsing + WebGL2 I420 shader pixel fidelity.
 * 2. WebGL2 NV12 (`R8` + `RG8`) shader + steady-state `texSubImage2D` pixel updates.
 * 3. Real WebCodecs `VideoDecoder` H.264 Annex-B decoding + `drawVideoFrame` on the same
 *    WebGL2 canvas, followed by forced runtime error fallback to NV12 on the same canvas.
 *
 * Usage (on local workstation):
 *   bun scripts/e2e-video-local.ts
 *   HEADED=1 bun scripts/e2e-video-local.ts  # real GPU + WebCodecs H.264 decode check
 */

import { existsSync } from "node:fs";
import os from "node:os";
import path from "node:path";

const REPO_ROOT = path.resolve(import.meta.dir, "..");
const DESKTOP_DIR = path.join(REPO_ROOT, "apps/desktop");
const PORT = 4179;
const BASE_URL = `http://127.0.0.1:${PORT}`;

interface BrowserE2EResult {
  glRenderer: string;
  webgl2I420Rgb: [number, number, number];
  webgl2Nv12Rgb: [number, number, number];
  webcodecsSupported: boolean;
  webcodecsDecodedRgb: [number, number, number] | null;
  drawVideoFrameOk: boolean | null;
  postFallbackOk: boolean;
  contextLost: boolean;
  glErrorAfterVideoFrame: number | null;
  glErrorAfterFallback: number | null;
  fallbackTriggeredCount: number;
  postFallbackNv12Rgb: [number, number, number];
}

async function waitForServer(url: string, timeoutMs: number): Promise<void> {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    try {
      const res = await fetch(url);
      if (res.ok) {
        return;
      }
    } catch {
      // Server still starting
    }
    await Bun.sleep(250);
  }
  throw new Error(`Timed out waiting for Vite dev server at ${url}`);
}

function findLocalBrowserExecutable(): string | undefined {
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

type PlaywrightModule = {
  chromium: {
    launch: (opts?: Record<string, unknown>) => Promise<{
      newPage: () => Promise<{
        goto: (url: string, opts?: Record<string, unknown>) => Promise<unknown>;
        evaluate: <T>(fn: () => Promise<T>) => Promise<T>;
      }>;
      close: () => Promise<void>;
    }>;
  };
};

async function loadPlaywright(): Promise<PlaywrightModule> {
  const globalBunModules = path.join(os.homedir(), ".bun", "install", "global", "node_modules");
  const specifiers = [
    "playwright-core",
    "playwright",
    path.join(globalBunModules, "playwright-core", "index.mjs"),
    path.join(globalBunModules, "playwright-core", "index.js"),
    path.join(globalBunModules, "playwright", "index.mjs"),
    path.join(globalBunModules, "playwright", "index.js"),
  ];
  for (const specifier of specifiers) {
    try {
      return (await import(specifier)) as PlaywrightModule;
    } catch {
      // Try next candidate
    }
  }
  throw new Error(
    "Neither `playwright-core` nor `playwright` is installed. Install once with `bun add -g playwright-core` (lightweight, uses your system Chrome/Edge without downloading a browser) and re-run `bun scripts/e2e-video-local.ts`.",
  );
}

async function main(): Promise<void> {
  const playwright = await loadPlaywright();

  const viteProc = Bun.spawn(
    ["bun", "--bun", "../../node_modules/.bin/vite", "--host", "127.0.0.1", "--port", String(PORT)],
    {
      cwd: DESKTOP_DIR,
      stdout: "pipe",
      stderr: "pipe",
    },
  );

  try {
    await waitForServer(BASE_URL, 20_000);
    const headed = process.env.HEADED === "1" || process.env.HEADED === "true";
    const executablePath = findLocalBrowserExecutable();
    const browser = await playwright.chromium.launch({
      headless: !headed,
      ...(executablePath ? { executablePath } : {}),
      args: headed ? ["--enable-webgl"] : ["--enable-webgl", "--enable-unsafe-swiftshader"],
    });

    try {
      const page = await browser.newPage();
      await page.goto(BASE_URL, { waitUntil: "domcontentloaded" });

      const result = await page.evaluate<BrowserE2EResult>(async () => {
        const [
          { parseVideoWireFrame },
          { WebGlYuvRenderer },
          { isWebCodecsH264Supported, WebCodecsH264Decoder },
        ] = await Promise.all([
          import("/src/features/call/lib/video-wire.ts"),
          import("/src/features/call/lib/webgl-yuv-renderer.ts"),
          import("/src/features/call/lib/webcodecs-h264-decoder.ts"),
        ]);

        function wrapWire(
          stream: number,
          format: number,
          flags: number,
          width: number,
          height: number,
          tsMs: number,
          payload: Uint8Array,
        ): Uint8Array {
          const out = new Uint8Array(16 + payload.byteLength);
          out[0] = 0x41;
          out[1] = 0x56;
          out[2] = 1;
          out[3] = stream;
          out[4] = format;
          out[5] = flags;
          const v = new DataView(out.buffer);
          v.setUint16(6, width, true);
          v.setUint16(8, height, true);
          v.setUint32(10, tsMs, true);
          out.set(payload, 16);
          return out;
        }

        function sampleCenterRgb(srcCanvas: HTMLCanvasElement): [number, number, number] {
          const probe = document.createElement("canvas");
          probe.width = srcCanvas.width;
          probe.height = srcCanvas.height;
          const ctx = probe.getContext("2d");
          if (!ctx) {
            throw new Error("2D probe context unavailable");
          }
          ctx.drawImage(srcCanvas, 0, 0);
          const px = ctx.getImageData(
            Math.floor(srcCanvas.width / 2),
            Math.floor(srcCanvas.height / 2),
            1,
            1,
          ).data;
          return [px[0] ?? 0, px[1] ?? 0, px[2] ?? 0];
        }

        const canvas = document.createElement("canvas");
        canvas.width = 64;
        canvas.height = 64;
        document.body.append(canvas);
        const renderer = new WebGlYuvRenderer(canvas);
        const gl = canvas.getContext("webgl2");
        const glRenderer = gl ? String(gl.getParameter(gl.RENDERER)) : "2d-fallback";

        // 1. I420 pure red (Y=82, U=90, V=240 in BT.601 limited range).
        const i420 = new Uint8Array((64 * 64 * 3) / 2);
        i420.fill(82, 0, 64 * 64);
        i420.fill(90, 64 * 64, 64 * 64 + 32 * 32);
        i420.fill(240, 64 * 64 + 32 * 32);
        const parsedI420 = parseVideoWireFrame(wrapWire(1, 0, 1, 64, 64, 10, i420));
        if (!parsedI420 || parsedI420.format !== "i420") {
          throw new Error("Failed to parse I420 wire packet");
        }
        renderer.drawYuv("i420", parsedI420.width, parsedI420.height, parsedI420.payload);
        const webgl2I420Rgb = sampleCenterRgb(canvas);

        // 2. NV12 pure blue (Y=41, U=240, V=110) + steady-state texSubImage2D update.
        const nv12 = new Uint8Array((64 * 64 * 3) / 2);
        nv12.fill(41, 0, 64 * 64);
        for (let i = 64 * 64; i < nv12.byteLength; i += 2) {
          nv12[i] = 240;
          nv12[i + 1] = 110;
        }
        const parsedNv12 = parseVideoWireFrame(wrapWire(0, 1, 1, 64, 64, 20, nv12));
        if (!parsedNv12 || parsedNv12.format !== "nv12") {
          throw new Error("Failed to parse NV12 wire packet");
        }
        renderer.drawYuv("nv12", parsedNv12.width, parsedNv12.height, parsedNv12.payload);
        renderer.drawYuv("nv12", parsedNv12.width, parsedNv12.height, parsedNv12.payload);
        const webgl2Nv12Rgb = sampleCenterRgb(canvas);

        // 3. Real WebCodecs H.264 encode -> wire -> WebCodecsH264Decoder -> drawVideoFrame -> fallback.
        const webcodecsSupported = await isWebCodecsH264Supported();
        let webcodecsDecodedRgb: [number, number, number] | null = null;
        let drawVideoFrameOk: boolean | null = null;
        let glErrorAfterVideoFrame: number | null = null;
        let fallbackTriggeredCount = 0;

        if (webcodecsSupported && typeof VideoEncoder !== "undefined") {
          const greenSrc = document.createElement("canvas");
          greenSrc.width = 128;
          greenSrc.height = 96;
          const gctx = greenSrc.getContext("2d");
          if (gctx) {
            gctx.fillStyle = "rgb(0, 220, 0)";
            gctx.fillRect(0, 0, 128, 96);
          }
          const chunks: Uint8Array[] = [];
          const enc = new VideoEncoder({
            output: (chunk) => {
              const bytes = new Uint8Array(chunk.byteLength);
              chunk.copyTo(bytes);
              chunks.push(bytes);
            },
            error: () => undefined,
          });
          enc.configure({
            codec: "avc1.42001f",
            width: 128,
            height: 96,
            bitrate: 500_000,
            framerate: 30,
            avc: { format: "annexb" },
          });
          const vf = new VideoFrame(greenSrc, { timestamp: 0 });
          enc.encode(vf, { keyFrame: true });
          vf.close();
          await enc.flush();
          enc.close();

          if (chunks.length > 0) {
            const firstChunk = chunks[0];
            if (firstChunk) {
              const h264Wire = parseVideoWireFrame(wrapWire(0, 2, 1, 128, 96, 33, firstChunk));
              if (!h264Wire || h264Wire.format !== "h264") {
                throw new Error("Failed to parse H.264 wire packet");
              }
              await new Promise<void>((resolve) => {
                const timer = setTimeout(resolve, 2000);
                const dec = new WebCodecsH264Decoder({
                  onFrame: (decoded) => {
                    drawVideoFrameOk = renderer.drawVideoFrame(decoded);
                    glErrorAfterVideoFrame = gl ? gl.getError() : null;
                    webcodecsDecodedRgb = sampleCenterRgb(canvas);
                    clearTimeout(timer);
                    resolve();
                  },
                  onFallbackRequired: () => {
                    fallbackTriggeredCount += 1;
                    clearTimeout(timer);
                    resolve();
                  },
                });
                dec.decode(h264Wire.payload, true, h264Wire.timestampMs);
              });
            }
          }
        }

        // Trigger forced runtime error fallback and verify NV12 renders on the SAME canvas.
        await new Promise<void>((resolve) => {
          const timer = setTimeout(resolve, 1500);
          const brokenDec = new WebCodecsH264Decoder({
            onFrame: () => undefined,
            onFallbackRequired: () => {
              fallbackTriggeredCount += 1;
              clearTimeout(timer);
              resolve();
            },
          });
          brokenDec.decode(new Uint8Array([0, 0, 0, 1, 0x65, 0xff, 0xff, 0xff]), true, 66);
        });

        // Draw green NV12 (Y=145, U=54, V=34) on the exact same WebGL2 canvas after fallback.
        const greenNv12 = new Uint8Array((64 * 64 * 3) / 2);
        greenNv12.fill(145, 0, 64 * 64);
        for (let i = 64 * 64; i < greenNv12.byteLength; i += 2) {
          greenNv12[i] = 54;
          greenNv12[i + 1] = 34;
        }
        const postFallbackOk = renderer.drawYuv("nv12", 64, 64, greenNv12);
        const glErrorAfterFallback = gl ? gl.getError() : null;
        const contextLost = gl ? gl.isContextLost() : false;
        const postFallbackNv12Rgb = sampleCenterRgb(canvas);
        renderer.dispose();

        return {
          glRenderer,
          webgl2I420Rgb,
          webgl2Nv12Rgb,
          webcodecsSupported,
          webcodecsDecodedRgb,
          drawVideoFrameOk,
          postFallbackOk,
          contextLost,
          glErrorAfterVideoFrame,
          glErrorAfterFallback,
          fallbackTriggeredCount,
          postFallbackNv12Rgb,
        };
      });

      console.log("[e2e-video-local] Browser result:", JSON.stringify(result, null, 2));

      const [r1, g1, b1] = result.webgl2I420Rgb;
      if (!(r1 > 200 && g1 < 50 && b1 < 50)) {
        throw new Error(`WebGL2 I420 red check failed: got rgb(${r1},${g1},${b1})`);
      }
      const [r2, g2, b2] = result.webgl2Nv12Rgb;
      if (!(b2 > 200 && r2 < 50 && g2 < 50)) {
        throw new Error(`WebGL2 NV12 blue check failed: got rgb(${r2},${g2},${b2})`);
      }
      if (headed && result.webcodecsSupported && !result.webcodecsDecodedRgb) {
        throw new Error(
          `HEADED=1 expected WebCodecs H.264 decode to render a frame, got null (glRenderer=${result.glRenderer})`,
        );
      }
      if (result.webcodecsDecodedRgb) {
        const [r3, g3, b3] = result.webcodecsDecodedRgb;
        if (!(g3 > 170 && r3 < 80 && b3 < 80)) {
          throw new Error(`WebCodecs H.264 green check failed: got rgb(${r3},${g3},${b3})`);
        }
      }
      const [r4, g4, b4] = result.postFallbackNv12Rgb;
      if (!(g4 > 170 && r4 < 70 && b4 < 70)) {
        throw new Error(`Post-fallback NV12 green check failed: got rgb(${r4},${g4},${b4})`);
      }

      console.log("✓ Local Browser WebGL2 + WebCodecs Video Pipeline E2E PASSED.");
    } finally {
      await browser.close();
    }
  } finally {
    viteProc.kill();
  }
}

await main();
