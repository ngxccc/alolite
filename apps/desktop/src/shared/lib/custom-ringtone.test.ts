import { describe, expect, it } from "bun:test";
import { isAllowedRingtoneFileName } from "./custom-ringtone";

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
});
