/** The backend API. Same origin: the binary serves these pages (the dev server proxies). */
export interface TranscriptionStatus {
  status: string;
  progress: number | null;
  error_message: string | null;
  queue_position?: number | null;
}

export interface SystemStatus {
  components: { key: string; label: string; size: number; present: boolean; progress: number | null; error: string | null }[];
  gpus: { index: number; name: string }[];
  device: string;
  selected: string;
}

export interface HistoryItem {
  job_id: string;
  filename_suggestion: string;
  model: string;
  created_at: number;
}

export interface WordTimestamp {
  word: string;
  start: number;
  end: number;
  probability: number | null;
}

export interface Transcript {
  job_id?: string;
  status?: string;
  transcript: string;
  filename_suggestion: string;
  words?: WordTimestamp[];
  word_timestamps_enabled?: boolean;
  word_timestamp_warnings?: { non_positive_duration: number; duration_over_2_seconds: number };
}

export interface DownloadFormat {
  format_id: string;
  label: string;
  width: number | null;
  height: number | null;
  fps: number | null;
  video_codec: string | null;
  video_bitrate_bps?: number | null;
  manifest_bandwidth_bps?: number | null;
  estimated_size_bytes: number | null;
}

export interface Inspection {
  inspection_id: string;
  platform: string;
  title: string | null;
  duration_seconds: number | null;
  thumbnail_url: string | null;
  download_available: boolean;
  formats: DownloadFormat[];
  recommended_format_id: string | null;
  message: string | null;
}

export interface DownloadStatus {
  status: string;
  progress: number | null;
  stage_progress?: number | null;
  downloaded_bytes: number;
  total_bytes: number | null;
  speed_bytes_per_second: number | null;
  eta_seconds: number | null;
  error_message: string | null;
  queue_position?: number | null;
}

export interface DownloadResult {
  job_id: string;
  filename: string;
  title: string | null;
  platform: string;
  file_size_bytes: number;
  duration_seconds: number | null;
  width: number | null;
  height: number | null;
  fps: number | null;
  video_codec: string | null;
  audio_codec: string | null;
  video_bitrate_bps: number | null;
  audio_bitrate_bps: number | null;
  container: string | null;
  acquisition_method: string;
  reencoded: boolean;
  full_decode_passed: boolean;
  sha256: string;
  file_url: string;
  preview_url: string;
  completed_at: string;
}

export async function api<T>(path: string, init?: RequestInit): Promise<T> {
  const response = await fetch(path, { cache: "no-store", ...init });
  if (!response.ok) {
    const body = (await response.json().catch(() => null)) as { detail?: unknown } | null;
    throw new Error(typeof body?.detail === "string" ? body.detail : `Permintaan gagal (HTTP ${response.status}).`);
  }
  return (await response.json()) as T;
}

export const postJson = <T>(path: string, body: unknown): Promise<T> =>
  api<T>(path, { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) });
