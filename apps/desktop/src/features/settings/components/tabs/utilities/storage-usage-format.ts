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
  const safe = (n: number) => (Number.isFinite(n) && n > 0 ? Math.floor(n) : 0);
  return (
    safe(usage.database_bytes) +
    safe(usage.media_cache_bytes) +
    safe(usage.rendered_cache_bytes) +
    safe(usage.logs_bytes)
  );
}

export function computeStorageSegments(usage: StorageUsageInput) {
  const total = computeStorageTotalBytes(usage);
  const pct = (bytes: number) => (total > 0 && bytes > 0 ? (bytes / total) * 100 : 0);

  return [
    {
      key: "database",
      label: "Cơ sở dữ liệu (history.db)",
      bytes: Math.max(0, Math.floor(usage.database_bytes)),
      percent: pct(usage.database_bytes),
      barClassName: "bg-primary",
    },
    {
      key: "media_cache",
      label: "Bộ nhớ đệm media",
      bytes: Math.max(0, Math.floor(usage.media_cache_bytes)),
      percent: pct(usage.media_cache_bytes),
      barClassName: "bg-chart-2",
    },
    {
      key: "rendered_cache",
      label: "Ảnh thu nhỏ / rendered",
      bytes: Math.max(0, Math.floor(usage.rendered_cache_bytes)),
      percent: pct(usage.rendered_cache_bytes),
      barClassName: "bg-chart-3",
    },
    {
      key: "logs",
      label: "Nhật ký (logs)",
      bytes: Math.max(0, Math.floor(usage.logs_bytes)),
      percent: pct(usage.logs_bytes),
      barClassName: "bg-muted-foreground/50",
    },
  ] as const;
}
