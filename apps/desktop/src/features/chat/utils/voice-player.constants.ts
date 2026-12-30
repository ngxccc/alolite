/**
 * Playback speed constants for inline voice message player (#329).
 */

export const VOICE_PLAYBACK_SPEEDS = [1, 1.5, 2] as const;
/** Minimum accepted voice recording duration (ms), matching Rust `MIN_VOICE_DURATION_MS`. */
export const MIN_VOICE_RECORDING_MS = 200;
