const MISSING = "Tidak tersedia";
const number = (value: number | null | undefined): value is number => typeof value === "number" && Number.isFinite(value);

export function formatBytes(value: number | null | undefined): string {
  if (!number(value)) return MISSING;
  if (value < 1024) return `${value} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let size = value / 1024;
  let unit = 0;
  while (size >= 1024 && unit < units.length - 1) {
    size /= 1024;
    unit += 1;
  }
  return `${size.toFixed(1)} ${units[unit]}`;
}

export function formatDuration(seconds: number | null | undefined): string {
  if (!number(seconds)) return MISSING;
  const total = Math.floor(seconds);
  return [Math.floor(total / 3600), Math.floor((total % 3600) / 60), total % 60].map((part) => String(part).padStart(2, "0")).join(":");
}

export function formatBitrate(value: number | null | undefined): string {
  if (!number(value)) return MISSING;
  if (value >= 1_000_000) return `${(value / 1_000_000).toFixed(2)} Mbps`;
  if (value >= 1_000) return `${(value / 1_000).toFixed(0)} kbps`;
  return `${value} bps`;
}

export function totalBitrate(bytes: number | null | undefined, seconds: number | null | undefined): number | null {
  if (!number(bytes) || !number(seconds) || seconds <= 0) return null;
  return Math.round((bytes * 8) / seconds);
}
