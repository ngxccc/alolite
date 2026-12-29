import { describe, expect, it } from "bun:test";
import { isAllowedRingtoneFileName, isSafeAudioDataUrl } from "./custom-ringtone";

describe("custom-ringtone (#338)", () => {
  it("accepts wav, mp3, ogg, flac, and opus extensions case-insensitively", () => {
    expect(isAllowedRingtoneFileName("chime.wav")).toBe(true);
    expect(isAllowedRingtoneFileName("ring.MP3")).toBe(true);
    expect(isAllowedRingtoneFileName("alert.ogg")).toBe(true);
    expect(isAllowedRingtoneFileName("studio.flac")).toBe(true);
    expect(isAllowedRingtoneFileName("tone.opus")).toBe(true);
  });

  it("rejects unsupported or extensionless filenames", () => {
    expect(isAllowedRingtoneFileName("notes.txt")).toBe(false);
    expect(isAllowedRingtoneFileName("video.mp4")).toBe(false);
    expect(isAllowedRingtoneFileName("malware.exe")).toBe(false);
    expect(isAllowedRingtoneFileName("noext")).toBe(false);
    expect(isAllowedRingtoneFileName("")).toBe(false);
  });

  it("accepts only allowlisted base64 audio data URLs", () => {
    expect(isSafeAudioDataUrl("data:audio/wav;base64,UklGRg==")).toBe(true);
    expect(isSafeAudioDataUrl("data:audio/mpeg;base64,//uQ")).toBe(true);
    expect(isSafeAudioDataUrl("data:audio/ogg;base64,T2dn")).toBe(true);
    expect(isSafeAudioDataUrl("data:text/html;base64,PHNjcmlwdD4=")).toBe(false);
    expect(isSafeAudioDataUrl("data:audio/svg+xml;base64,abc")).toBe(false);
    expect(isSafeAudioDataUrl("javascript:alert(1)")).toBe(false);
  });
});
