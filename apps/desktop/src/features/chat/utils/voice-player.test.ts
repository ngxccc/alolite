import { describe, expect, it, mock } from "bun:test";
import {
  claimActiveVoicePlayer,
  formatVoiceDuration,
  isSafeVoiceAudioUrl,
  isValidRecordingDurationMs,
  nextVoicePlaybackSpeed,
  releaseActiveVoicePlayer,
} from "./voice-player";

describe("voice-player (#329)", () => {
  it("formats voice durations safely as m:ss", () => {
    expect(formatVoiceDuration(0)).toBe("0:00");
    expect(formatVoiceDuration(-5)).toBe("0:00");
    expect(formatVoiceDuration(Number.NaN)).toBe("0:00");
    expect(formatVoiceDuration(9)).toBe("0:09");
    expect(formatVoiceDuration(75.8)).toBe("1:15");
  });

  it("cycles playback speed cleanly through 1x, 1.5x, and 2x", () => {
    expect(nextVoicePlaybackSpeed(1)).toBe(1.5);
    expect(nextVoicePlaybackSpeed(1.5)).toBe(2);
    expect(nextVoicePlaybackSpeed(2)).toBe(1);
    expect(nextVoicePlaybackSpeed(3)).toBe(1);
  });

  it("rejects empty or ultra-short recordings under 200 ms", () => {
    expect(isValidRecordingDurationMs(0)).toBe(false);
    expect(isValidRecordingDurationMs(199)).toBe(false);
    expect(isValidRecordingDurationMs(200)).toBe(true);
    expect(isValidRecordingDurationMs(4200)).toBe(true);
  });

  it("allows only safe voice audio URL schemes", () => {
    expect(isSafeVoiceAudioUrl("https://cdn.example/v.aac")).toBe(true);
    expect(isSafeVoiceAudioUrl("blob:https://app.local/123")).toBe(true);
    expect(isSafeVoiceAudioUrl("asset://localhost/voice.m4a")).toBe(true);
    expect(isSafeVoiceAudioUrl("javascript:alert(1)")).toBe(false);
    expect(isSafeVoiceAudioUrl("file:///etc/passwd")).toBe(false);
    expect(isSafeVoiceAudioUrl("asset://localhost/../secret.wav")).toBe(false);
  });

  it("pauses previously active voice player when another player starts", () => {
    const pauseA = mock(() => undefined);
    const pauseB = mock(() => undefined);

    claimActiveVoicePlayer("msg-a", pauseA);
    claimActiveVoicePlayer("msg-b", pauseB);
    expect(pauseA).toHaveBeenCalledTimes(1);
    expect(pauseB).toHaveBeenCalledTimes(0);

    releaseActiveVoicePlayer("msg-b");
  });
});
