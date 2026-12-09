const DEFAULT_AVC_CODEC = "avc1.42001f";
const MAX_DECODE_QUEUE_SIZE = 8;

function hex2(byte: number): string {
  return byte.toString(16).padStart(2, "0");
}

/**
 * Extracts the RFC 6381 AVC codec string (`avc1.PPCCLL`) from the first H.264
 * Annex-B SPS NAL unit (type 7), falling back to Baseline Level 3.1.
 */
export function extractAvcCodecFromAnnexB(annexB: Uint8Array): string {
  const len = annexB.byteLength;
  let i = 0;
  while (i + 4 < len) {
    let startLen = 0;
    if (annexB[i] === 0 && annexB[i + 1] === 0 && annexB[i + 2] === 1) {
      startLen = 3;
    } else if (
      i + 5 < len &&
      annexB[i] === 0 &&
      annexB[i + 1] === 0 &&
      annexB[i + 2] === 0 &&
      annexB[i + 3] === 1
    ) {
      startLen = 4;
    }
    if (startLen > 0) {
      const nalIdx = i + startLen;
      const nalType = (annexB[nalIdx] ?? 0) & 0x1f;
      if (nalType === 7 && nalIdx + 3 < len) {
        const profile = annexB[nalIdx + 1] ?? 0x42;
        const constraints = annexB[nalIdx + 2] ?? 0x00;
        const level = annexB[nalIdx + 3] ?? 0x1f;
        return `avc1.${hex2(profile)}${hex2(constraints)}${hex2(level)}`;
      }
      i = nalIdx + 1;
    } else {
      i += 1;
    }
  }
  return DEFAULT_AVC_CODEC;
}

export async function isWebCodecsH264Supported(): Promise<boolean> {
  if (typeof VideoDecoder === "undefined" || typeof EncodedVideoChunk === "undefined") {
    return false;
  }
  try {
    const res = await VideoDecoder.isConfigSupported({
      codec: DEFAULT_AVC_CODEC,
      optimizeForLatency: true,
    });
    return Boolean(res.supported);
  } catch {
    return false;
  }
}

export interface WebCodecsH264DecoderOptions {
  onFrame: (frame: VideoFrame) => void;
  onFallbackRequired: (reason: string) => void;
}

/**
 * Wraps the browser WebCodecs `VideoDecoder` for H.264 Annex-B call streams.
 *
 * Guarantees:
 * - Drops delta frames until an IDR keyframe arrives (avoids WebCodecs DataError).
 * - Always calls `frame.close()` in a `finally` block so GPU textures never leak.
 * - Triggers `onFallbackRequired` once on any configure/decode/runtime error so
 *   the caller can switch Rust back to decoded YUV delivery.
 */
export class WebCodecsH264Decoder {
  private readonly onFrame: (frame: VideoFrame) => void;
  private readonly onFallbackRequired: (reason: string) => void;
  private decoder: VideoDecoder | null = null;
  private configuredCodec: string | null = null;
  private waitingForKeyframe = true;
  private failed = false;
  private closed = false;

  constructor(options: WebCodecsH264DecoderOptions) {
    this.onFrame = options.onFrame;
    this.onFallbackRequired = options.onFallbackRequired;
  }

  decode(annexB: Uint8Array, isKeyframe: boolean, timestampMs: number): void {
    if (this.failed || this.closed || annexB.byteLength === 0) {
      return;
    }
    if (typeof VideoDecoder === "undefined" || typeof EncodedVideoChunk === "undefined") {
      this.triggerFallback("WebCodecs API unavailable");
      return;
    }
    if (this.waitingForKeyframe && !isKeyframe) {
      return;
    }

    if (isKeyframe) {
      const codec = extractAvcCodecFromAnnexB(annexB);
      if (!this.decoder || this.configuredCodec !== codec) {
        if (!this.configureDecoder(codec)) {
          return;
        }
      }
      this.waitingForKeyframe = false;
    }

    const decoder = this.decoder;
    if (decoder?.state !== "configured") {
      return;
    }

    if (decoder.decodeQueueSize > MAX_DECODE_QUEUE_SIZE && !isKeyframe) {
      this.waitingForKeyframe = true;
      return;
    }

    try {
      const chunk = new EncodedVideoChunk({
        type: isKeyframe ? "key" : "delta",
        timestamp: timestampMs * 1000,
        data: annexB,
      });
      decoder.decode(chunk);
    } catch (err) {
      this.triggerFallback(err instanceof Error ? err.message : String(err));
    }
  }

  private configureDecoder(codec: string): boolean {
    try {
      if (!this.decoder || this.decoder.state === "closed") {
        this.decoder = new VideoDecoder({
          output: (frame: VideoFrame) => {
            try {
              if (!this.closed && !this.failed) {
                this.onFrame(frame);
              }
            } finally {
              frame.close();
            }
          },
          error: (err: DOMException) => {
            this.triggerFallback(err.message || "WebCodecs VideoDecoder error");
          },
        });
      }
      this.decoder.configure({
        codec,
        optimizeForLatency: true,
        hardwareAcceleration: "prefer-hardware",
      });
      this.configuredCodec = codec;
      return true;
    } catch (err) {
      this.triggerFallback(err instanceof Error ? err.message : String(err));
      return false;
    }
  }

  private triggerFallback(reason: string): void {
    if (this.failed) {
      return;
    }
    this.failed = true;
    this.closeDecoder();
    if (!this.closed) {
      this.onFallbackRequired(reason);
    }
  }

  private closeDecoder(): void {
    if (!this.decoder) {
      return;
    }
    try {
      if (this.decoder.state !== "closed") {
        this.decoder.close();
      }
    } catch {
      // Ignore close errors on already-errored decoder
    }
    this.decoder = null;
    this.configuredCodec = null;
  }

  dispose(): void {
    this.closed = true;
    this.closeDecoder();
  }
}
