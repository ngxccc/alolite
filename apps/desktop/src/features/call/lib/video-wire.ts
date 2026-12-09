export const VIDEO_WIRE_MAGIC_0 = 0x41;
export const VIDEO_WIRE_MAGIC_1 = 0x56;
export const VIDEO_WIRE_VERSION = 1;
export const VIDEO_WIRE_HEADER_LEN = 16;
export const VIDEO_WIRE_FLAG_KEYFRAME = 0x01;
export const MAX_VIDEO_FRAME_DIM = 3840;
export const MAX_VIDEO_WIRE_H264_BYTES = 2 * 1024 * 1024;

export type VideoWireStream = "remote" | "local";
export type VideoWireFormat = "i420" | "nv12" | "h264";

export interface ParsedVideoWireFrame {
  stream: VideoWireStream;
  format: VideoWireFormat;
  isKeyframe: boolean;
  width: number;
  height: number;
  timestampMs: number;
  payload: Uint8Array;
}

/**
 * Parses a binary call video frame emitted by `subscribe_call_video_stream`.
 *
 * Wire layout (16-byte little-endian header + payload):
 * - [0..2]:  magic "AV" (0x41, 0x56)
 * - [2]:     version (1)
 * - [3]:     stream (0 = remote, 1 = local)
 * - [4]:     format (0 = I420, 1 = NV12, 2 = H.264 Annex-B)
 * - [5]:     flags (bit 0 = keyframe)
 * - [6..8]:  width (u16 LE)
 * - [8..10]: height (u16 LE)
 * - [10..14]: timestamp_ms (u32 LE)
 * - [14..16]: reserved (u16 LE)
 * - [16..]:  payload bytes
 */
export function parseVideoWireFrame(bytes: Uint8Array): ParsedVideoWireFrame | null {
  if (bytes.byteLength < VIDEO_WIRE_HEADER_LEN) {
    return null;
  }
  if (
    bytes[0] !== VIDEO_WIRE_MAGIC_0 ||
    bytes[1] !== VIDEO_WIRE_MAGIC_1 ||
    bytes[2] !== VIDEO_WIRE_VERSION
  ) {
    return null;
  }

  let stream: VideoWireStream;
  if (bytes[3] === 0) {
    stream = "remote";
  } else if (bytes[3] === 1) {
    stream = "local";
  } else {
    return null;
  }

  let format: VideoWireFormat;
  if (bytes[4] === 0) {
    format = "i420";
  } else if (bytes[4] === 1) {
    format = "nv12";
  } else if (bytes[4] === 2) {
    format = "h264";
  } else {
    return null;
  }

  const flags = bytes[5] ?? 0;
  const isKeyframe = (flags & VIDEO_WIRE_FLAG_KEYFRAME) !== 0;
  const view = new DataView(bytes.buffer, bytes.byteOffset, VIDEO_WIRE_HEADER_LEN);
  const width = view.getUint16(6, true);
  const height = view.getUint16(8, true);
  const timestampMs = view.getUint32(10, true);
  const payload = bytes.subarray(VIDEO_WIRE_HEADER_LEN);

  if (format === "i420" || format === "nv12") {
    if (
      width === 0 ||
      height === 0 ||
      width > MAX_VIDEO_FRAME_DIM ||
      height > MAX_VIDEO_FRAME_DIM ||
      (width & 1) !== 0 ||
      (height & 1) !== 0
    ) {
      return null;
    }
    const expectedLen = (width * height * 3) / 2;
    if (payload.byteLength !== expectedLen) {
      return null;
    }
  } else {
    if (
      width > MAX_VIDEO_FRAME_DIM ||
      height > MAX_VIDEO_FRAME_DIM ||
      payload.byteLength === 0 ||
      payload.byteLength > MAX_VIDEO_WIRE_H264_BYTES
    ) {
      return null;
    }
  }

  return {
    stream,
    format,
    isKeyframe,
    width,
    height,
    timestampMs,
    payload,
  };
}
