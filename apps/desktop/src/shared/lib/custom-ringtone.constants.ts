/**
 * Allowed audio extensions and storage constants for custom ringtone & ringback (#338).
 */

export const CUSTOM_RINGTONE_STORAGE_KEY = "alolite.call.customRingtones";
/** Cap raw audio files at 2 MB so base64 (~2.67 MB) stays within typical localStorage quotas. */
export const MAX_CUSTOM_RINGTONE_BYTES = 2 * 1024 * 1024;
export const ALLOWED_RINGTONE_EXTENSIONS = ["wav", "mp3", "ogg", "flac", "opus"] as const;
export const CUSTOM_RINGTONE_ACCEPT = ".wav,.mp3,.ogg,.flac,.opus,audio/*";
