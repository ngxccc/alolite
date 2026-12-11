import { afterAll, beforeAll, describe, expect, test } from "bun:test";
import {
  type E2eBrowser,
  type E2ePage,
  isHeadedMode,
  launchE2eBrowser,
} from "../helpers/browser.helper";
import { startViteTestServer, type ViteTestServer } from "../helpers/vite-server.helper";

interface YuvPixelResult {
  glRenderer: string;
  rgb: [number, number, number];
  glError: number | null;
  contextLost: boolean;
}

interface WebCodecsFallbackResult {
  glRenderer: string;
  webcodecsSupported: boolean;
  webcodecsDecodedRgb: [number, number, number] | null;
  drawVideoFrameOk: boolean | null;
  glErrorAfterVideoFrame: number | null;
  fallbackTriggeredCount: number;
  postFallbackOk: boolean;
  postFallbackNv12Rgb: [number, number, number];
  glErrorAfterFallback: number | null;
  contextLost: boolean;
}

describe("Video Pipeline E2E (Real Chromium WebGL2 + WebCodecs)", () => {
  let server: ViteTestServer | null = null;
  let browser: E2eBrowser | null = null;
  let page: E2ePage | null = null;

  beforeAll(async () => {
    server = await startViteTestServer(4179);
    browser = await launchE2eBrowser();
    page = await browser.newPage();
    await page.goto(server.baseUrl, { waitUntil: "domcontentloaded" });
  }, 30_000);

  afterAll(async () => {
    await browser?.close();
    await server?.stop();
  });

  test("parses 16-byte LE wire packet and renders WebGL2 I420 red pixels accurately", async () => {
    if (!page) {
      throw new Error("Browser page not initialized");
    }

    const res = await page.evaluate<YuvPixelResult>(async () => {
      const wirePath = "/src/features/call/lib/video-wire.ts";
      const rendererPath = "/src/features/call/lib/webgl-yuv-renderer.ts";
      const [{ parseVideoWireFrame }, { WebGlYuvRenderer }] = (await Promise.all([
        import(wirePath),
        import(rendererPath),
      ])) as [
        typeof import("@/features/call/lib/video-wire"),
        typeof import("@/features/call/lib/webgl-yuv-renderer"),
      ];

      const i420 = new Uint8Array((64 * 64 * 3) / 2);
      i420.fill(82, 0, 64 * 64);
      i420.fill(90, 64 * 64, 64 * 64 + 32 * 32);
      i420.fill(240, 64 * 64 + 32 * 32);

      const wire = new Uint8Array(16 + i420.byteLength);
      wire[0] = 0x41;
      wire[1] = 0x56;
      wire[2] = 1;
      wire[3] = 1;
      wire[4] = 0;
      wire[5] = 1;
      const view = new DataView(wire.buffer);
      view.setUint16(6, 64, true);
      view.setUint16(8, 64, true);
      view.setUint32(10, 10, true);
      wire.set(i420, 16);

      const parsed = parseVideoWireFrame(wire);
      if (parsed?.format !== "i420") {
        throw new Error("Failed to parse I420 wire packet");
      }

      const canvas = document.createElement("canvas");
      canvas.width = 64;
      canvas.height = 64;
      document.body.append(canvas);
      const renderer = new WebGlYuvRenderer(canvas);
      const gl = canvas.getContext("webgl2");
      const glRenderer = gl ? String(gl.getParameter(gl.RENDERER)) : "2d-fallback";

      renderer.drawYuv("i420", parsed.width, parsed.height, parsed.payload);

      const probe = document.createElement("canvas");
      probe.width = 64;
      probe.height = 64;
      const ctx = probe.getContext("2d");
      if (!ctx) {
        throw new Error("2D probe context unavailable");
      }
      ctx.drawImage(canvas, 0, 0);
      const px = ctx.getImageData(32, 32, 1, 1).data;
      const glError = gl ? gl.getError() : null;
      const contextLost = gl ? gl.isContextLost() : false;

      renderer.dispose();
      canvas.remove();

      return {
        glRenderer,
        rgb: [px[0] ?? 0, px[1] ?? 0, px[2] ?? 0],
        glError,
        contextLost,
      };
    });

    expect(res.contextLost).toBe(false);
    expect(res.glError).toBe(0);
    expect(res.rgb[0]).toBeGreaterThan(200);
    expect(res.rgb[1]).toBeLessThan(50);
    expect(res.rgb[2]).toBeLessThan(50);
  });

  test("renders WebGL2 NV12 blue pixels and steady-state texSubImage2D updates", async () => {
    if (!page) {
      throw new Error("Browser page not initialized");
    }

    const res = await page.evaluate<YuvPixelResult>(async () => {
      const wirePath = "/src/features/call/lib/video-wire.ts";
      const rendererPath = "/src/features/call/lib/webgl-yuv-renderer.ts";
      const [{ parseVideoWireFrame }, { WebGlYuvRenderer }] = (await Promise.all([
        import(wirePath),
        import(rendererPath),
      ])) as [
        typeof import("@/features/call/lib/video-wire"),
        typeof import("@/features/call/lib/webgl-yuv-renderer"),
      ];

      const nv12 = new Uint8Array((64 * 64 * 3) / 2);
      nv12.fill(41, 0, 64 * 64);
      for (let i = 64 * 64; i < nv12.byteLength; i += 2) {
        nv12[i] = 240;
        nv12[i + 1] = 110;
      }

      const wire = new Uint8Array(16 + nv12.byteLength);
      wire[0] = 0x41;
      wire[1] = 0x56;
      wire[2] = 1;
      wire[3] = 0;
      wire[4] = 1;
      wire[5] = 1;
      const view = new DataView(wire.buffer);
      view.setUint16(6, 64, true);
      view.setUint16(8, 64, true);
      view.setUint32(10, 20, true);
      wire.set(nv12, 16);

      const parsed = parseVideoWireFrame(wire);
      if (parsed?.format !== "nv12") {
        throw new Error("Failed to parse NV12 wire packet");
      }

      const canvas = document.createElement("canvas");
      canvas.width = 64;
      canvas.height = 64;
      document.body.append(canvas);
      const renderer = new WebGlYuvRenderer(canvas);
      const gl = canvas.getContext("webgl2");
      const glRenderer = gl ? String(gl.getParameter(gl.RENDERER)) : "2d-fallback";

      // First call allocates textures; second call exercises steady-state texSubImage2D.
      renderer.drawYuv("nv12", parsed.width, parsed.height, parsed.payload);
      renderer.drawYuv("nv12", parsed.width, parsed.height, parsed.payload);

      const probe = document.createElement("canvas");
      probe.width = 64;
      probe.height = 64;
      const ctx = probe.getContext("2d");
      if (!ctx) {
        throw new Error("2D probe context unavailable");
      }
      ctx.drawImage(canvas, 0, 0);
      const px = ctx.getImageData(32, 32, 1, 1).data;
      const glError = gl ? gl.getError() : null;
      const contextLost = gl ? gl.isContextLost() : false;

      renderer.dispose();
      canvas.remove();

      return {
        glRenderer,
        rgb: [px[0] ?? 0, px[1] ?? 0, px[2] ?? 0],
        glError,
        contextLost,
      };
    });

    expect(res.contextLost).toBe(false);
    expect(res.glError).toBe(0);
    expect(res.rgb[2]).toBeGreaterThan(200);
    expect(res.rgb[0]).toBeLessThan(50);
    expect(res.rgb[1]).toBeLessThan(50);
  });

  test("decodes WebCodecs H.264 Annex-B via drawVideoFrame and recovers NV12 on the same canvas", async () => {
    if (!page) {
      throw new Error("Browser page not initialized");
    }

    const res = await page.evaluate<WebCodecsFallbackResult>(async () => {
      const wirePath = "/src/features/call/lib/video-wire.ts";
      const rendererPath = "/src/features/call/lib/webgl-yuv-renderer.ts";
      const decoderPath = "/src/features/call/lib/webcodecs-h264-decoder.ts";
      const [
        { parseVideoWireFrame },
        { WebGlYuvRenderer },
        { isWebCodecsH264Supported, WebCodecsH264Decoder },
      ] = (await Promise.all([import(wirePath), import(rendererPath), import(decoderPath)])) as [
        typeof import("@/features/call/lib/video-wire"),
        typeof import("@/features/call/lib/webgl-yuv-renderer"),
        typeof import("@/features/call/lib/webcodecs-h264-decoder"),
      ];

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

        const firstChunk = chunks[0];
        if (firstChunk) {
          const wire = new Uint8Array(16 + firstChunk.byteLength);
          wire[0] = 0x41;
          wire[1] = 0x56;
          wire[2] = 1;
          wire[3] = 0;
          wire[4] = 2;
          wire[5] = 1;
          const view = new DataView(wire.buffer);
          view.setUint16(6, 128, true);
          view.setUint16(8, 96, true);
          view.setUint32(10, 33, true);
          wire.set(firstChunk, 16);

          const h264Wire = parseVideoWireFrame(wire);
          if (h264Wire?.format !== "h264") {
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

      // Force runtime decoder error fallback, then draw NV12 green on the exact same canvas.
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
      canvas.remove();

      return {
        glRenderer,
        webcodecsSupported,
        webcodecsDecodedRgb,
        drawVideoFrameOk,
        glErrorAfterVideoFrame,
        fallbackTriggeredCount,
        postFallbackOk,
        postFallbackNv12Rgb,
        glErrorAfterFallback,
        contextLost,
      };
    });

    expect(res.contextLost).toBe(false);
    expect(res.postFallbackOk).toBe(true);
    expect(res.glErrorAfterFallback).toBe(0);

    if (isHeadedMode() && res.webcodecsSupported) {
      expect(res.webcodecsDecodedRgb).not.toBeNull();
    }
    if (res.webcodecsDecodedRgb) {
      expect(res.drawVideoFrameOk).toBe(true);
      expect(res.glErrorAfterVideoFrame).toBe(0);
      expect(res.webcodecsDecodedRgb[1]).toBeGreaterThan(170);
      expect(res.webcodecsDecodedRgb[0]).toBeLessThan(80);
      expect(res.webcodecsDecodedRgb[2]).toBeLessThan(80);
    }

    expect(res.postFallbackNv12Rgb[1]).toBeGreaterThan(170);
    expect(res.postFallbackNv12Rgb[0]).toBeLessThan(70);
    expect(res.postFallbackNv12Rgb[2]).toBeLessThan(70);
  }, 15_000);
});
