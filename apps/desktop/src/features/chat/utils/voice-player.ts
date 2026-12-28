/**
 * Pure formatting, playback speed cycling, and single-active-player coordination (#329).
 */

import { VOICE_PLAYBACK_SPEEDS } from "./voice-player.constants";

export function formatVoiceDuration(seconds: number): string {
  if (!Number.isFinite(seconds) || seconds <= 0) {
    return "0:00";
  }
  const total = Math.floor(seconds);
  const mins = Math.floor(total / 60);
  const secs = total % 60;
  return `${mins}:${secs.toString().padStart(2, "0")}`;
}

export function nextVoicePlaybackSpeed(current: number): 1 | 1.5 | 2 {
  const idx = VOICE_PLAYBACK_SPEEDS.indexOf(current as 1 | 1.5 | 2);
  if (idx < 0 || idx === VOICE_PLAYBACK_SPEEDS.length - 1) {
    return VOICE_PLAYBACK_SPEEDS[0];
  }
  return VOICE_PLAYBACK_SPEEDS[idx + 1] ?? 1;
}

export function isValidRecordingDurationMs(durationMs: number): boolean {
  return Number.isFinite(durationMs) && durationMs >= 300;
}

let activePlayer: { id: string; pause: () => void } | null = null;

/**
 * Ensures only one voice message plays at a time by pausing the previously active player.
 */
export function claimActiveVoicePlayer(id: string, pause: () => void): void {
  if (activePlayer && activePlayer.id !== id) {
    activePlayer.pause();
  }
  activePlayer = { id, pause };
}

export function releaseActiveVoicePlayer(id: string): void {
  if (activePlayer?.id === id) {
    activePlayer = null;
  }
}
