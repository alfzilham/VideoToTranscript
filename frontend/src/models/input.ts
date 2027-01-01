/** Checks done before anything is sent; the backend checks again. */
export const MAX_UPLOAD_BYTES = 2 * 1024 ** 3;
export const ALLOWED_EXTENSIONS = [".mp4", ".mkv", ".mov", ".webm", ".mp3", ".wav"];
export const CLIP_ERROR = "Isi waktu mulai dan akhir dengan nilai valid; waktu akhir harus lebih besar.";

export function isYoutubeUrl(value: string): boolean {
  try {
    const url = new URL(value.trim());
    const host = url.hostname.toLowerCase();
    return (
      (url.protocol === "http:" || url.protocol === "https:") &&
      (host === "youtube.com" || host.endsWith(".youtube.com") || host === "youtu.be") &&
      (url.port === "" || url.port === "80" || url.port === "443") &&
      !url.username && !url.password && url.pathname.replaceAll("/", "").length > 0
    );
  } catch {
    return false;
  }
}

export function fileError(file: { name: string; size: number }): string | null {
  const extension = "." + (file.name.split(".").pop() || "").toLowerCase();
  if (!ALLOWED_EXTENSIONS.includes(extension)) return "Format tidak didukung. Pilih MP4, MKV, MOV, WEBM, MP3, atau WAV.";
  if (file.size === 0) return "File tidak boleh kosong.";
  if (file.size > MAX_UPLOAD_BYTES) return `Ukuran file melebihi batas ${Math.floor(MAX_UPLOAD_BYTES / 1024 ** 2)} MB.`;
  return null;
}

export interface Clip {
  start: number | null;
  end: number | null;
}

/** Both empty or a valid range; `null` when it is neither. */
export function parseClip(startText: string, endText: string): Clip | null {
  const start = startText.trim() ? Number(startText) : null;
  const end = endText.trim() ? Number(endText) : null;
  if (start === null && end === null) return { start, end };
  if (start === null || end === null || !Number.isFinite(start) || !Number.isFinite(end) || start < 0 || end <= start) return null;
  return { start, end };
}
