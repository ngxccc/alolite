/**
 * Pure formatting and breakdown helpers for local storage usage (Relates to: #334).
 * Mirrors `StorageUsageBreakdown` in `crates/alolite-storage/src/usage.rs`.
 */

interface StorageUsageInput {
  database_bytes: number;
  media_cache_bytes: number;
  rendered_cache_bytes: number;
  logs_bytes: number;
}

const BYTE_UNITS = ["B", "KB", "MB", "GB", "TB"] as const;

function safeBytes(n: number): number {
  return Number.isFinite(n) && n > 0 ? Math.floor(n) : 0;
}

export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) {
    return "0 B";
  }
  const idx = Math.min(Math.floor(Math.log(bytes) / Math.log(1024)), BYTE_UNITS.length - 1);
  const value = bytes / 1024 ** idx;
  const formatted =
    idx === 0 ? `${Math.round(value)}` : value >= 10 ? value.toFixed(1) : value.toFixed(2);
  return `${formatted} ${BYTE_UNITS[idx]}`;
}

export function computeStorageTotalBytes(usage: StorageUsageInput): number {
  return (
    safeBytes(usage.database_bytes) +
    safeBytes(usage.media_cache_bytes) +
    safeBytes(usage.rendered_cache_bytes) +
    safeBytes(usage.logs_bytes)
  );
}

export function computeStorageSegments(usage: StorageUsageInput) {
  const db = safeBytes(usage.database_bytes);
  const media = safeBytes(usage.media_cache_bytes);
  const rendered = safeBytes(usage.rendered_cache_bytes);
  const logs = safeBytes(usage.logs_bytes);
  const total = db + media + rendered + logs;
  const pct = (bytes: number) => (total > 0 && bytes > 0 ? (bytes / total) * 100 : 0);

  return [
    {
      key: "database",
      label: "Cơ sở dữ liệu (history.db)",
      bytes: db,
      percent: pct(db),
      barClassName: "bg-primary",
    },
    {
      key: "media_cache",
      label: "Bộ nhớ đệm media",
      bytes: media,
      percent: pct(media),
      barClassName: "bg-online",
    },
    {
      key: "rendered_cache",
      label: "Ảnh thu nhỏ / rendered",
      bytes: rendered,
      percent: pct(rendered),
      barClassName: "bg-warning",
    },
    {
      key: "logs",
      label: "Nhật ký (logs)",
      bytes: logs,
      percent: pct(logs),
      barClassName: "bg-muted-foreground/50",
    },
  ] as const;
}
