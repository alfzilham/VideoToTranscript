export type Model = "small" | "medium";
export type JobStatus = "downloading" | "extracting" | "transcribing" | "done" | "error";

const LANGUAGE_NAMES: Record<string, string> = {
  af: "Afrikaans", am: "Amharic", ar: "Arabic", as: "Assamese", az: "Azerbaijani",
  ba: "Bashkir", be: "Belarusian", bg: "Bulgarian", bn: "Bengali", bo: "Tibetan",
  br: "Breton", bs: "Bosnian", ca: "Catalan", cs: "Czech", cy: "Welsh", da: "Danish",
  de: "German", el: "Greek", en: "English", es: "Spanish", et: "Estonian", eu: "Basque",
  fa: "Persian", fi: "Finnish", fo: "Faroese", fr: "French", gl: "Galician", gu: "Gujarati",
  ha: "Hausa", haw: "Hawaiian", he: "Hebrew", hi: "Hindi", hr: "Croatian", ht: "Haitian Creole",
  hu: "Hungarian", hy: "Armenian", id: "Indonesian", is: "Icelandic", it: "Italian", ja: "Japanese",
  jw: "Javanese", ka: "Georgian", kk: "Kazakh", km: "Khmer", kn: "Kannada", ko: "Korean",
  la: "Latin", lb: "Luxembourgish", ln: "Lingala", lo: "Lao", lt: "Lithuanian", lv: "Latvian",
  mg: "Malagasy", mi: "Maori", mk: "Macedonian", ml: "Malayalam", mn: "Mongolian", mr: "Marathi",
  ms: "Malay", mt: "Maltese", my: "Myanmar", ne: "Nepali", nl: "Dutch", nn: "Norwegian Nynorsk",
  no: "Norwegian", oc: "Occitan", pa: "Punjabi", pl: "Polish", ps: "Pashto", pt: "Portuguese",
  ro: "Romanian", ru: "Russian", sa: "Sanskrit", sd: "Sindhi", si: "Sinhala", sk: "Slovak",
  sl: "Slovenian", sn: "Shona", so: "Somali", sq: "Albanian", sr: "Serbian", su: "Sundanese",
  sv: "Swedish", sw: "Swahili", ta: "Tamil", te: "Telugu", tg: "Tajik", th: "Thai",
  tk: "Turkmen", tl: "Tagalog", tr: "Turkish", tt: "Tatar", uk: "Ukrainian", ur: "Urdu",
  uz: "Uzbek", vi: "Vietnamese", yi: "Yiddish", yo: "Yoruba", zh: "Chinese", yue: "Cantonese",
};

export function languageLabel(code: string): string {
  const name = LANGUAGE_NAMES[code];
  return name ? `${name} (${code})` : code;
}

export interface StatusResponse {
  status: JobStatus;
  progress: number;
  error_message: string | null;
}

export interface TranscriptResponse {
  job_id?: string;
  status?: string;
  transcript: string;
  filename_suggestion: string;
  words?: WordTimestamp[];
  word_timestamps_enabled?: boolean;
  word_timestamp_warnings?: { non_positive_duration: number; duration_over_2_seconds: number };
}

/** Resolve the word cue active at media time; zero/negative intervals are ignored. */
export function activeWordAt(words: WordTimestamp[], seconds: number): WordTimestamp | null {
  return words.find((item) => item.end > item.start && item.start <= seconds && seconds < item.end) ?? null;
}

/** Valid native word cues can be passed directly to timed subtitle/highlight renderers. */
export function validWordCues(words: WordTimestamp[]): WordTimestamp[] {
  return words.filter((item) => Number.isFinite(item.start) && Number.isFinite(item.end) && item.start >= 0 && item.end > item.start);
}

export interface WordTimestamp {
  word: string;
  start: number;
  end: number;
  probability: number | null;
}

export const API_URL = (process.env.NEXT_PUBLIC_API_URL || "http://127.0.0.1:8000").replace(/\/$/, "");
export const MAX_UPLOAD_BYTES = Number(process.env.NEXT_PUBLIC_MAX_UPLOAD_BYTES || "2147483648");
export const ALLOWED_EXTENSIONS = [".mp4", ".mkv", ".mov", ".webm", ".mp3", ".wav"];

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

export function getFileError(file: File): string | null {
  const ext = "." + (file.name.split(".").pop() || "").toLowerCase();
  if (!ALLOWED_EXTENSIONS.includes(ext)) {
    return "Format tidak didukung. Pilih MP4, MKV, MOV, WEBM, MP3, atau WAV.";
  }
  if (!Number.isFinite(MAX_UPLOAD_BYTES) || MAX_UPLOAD_BYTES <= 0) {
    return "Konfigurasi batas ukuran file tidak valid.";
  }
  if (file.size === 0) return "File tidak boleh kosong.";
  if (file.size > MAX_UPLOAD_BYTES) {
    return `Ukuran file melebihi batas ${Math.floor(MAX_UPLOAD_BYTES / 1024 ** 2)} MB.`;
  }
  return null;
}

export async function checkedResponse<T>(response: Response): Promise<T> {
  if (!response.ok) {
    const body: unknown = await response.json().catch(() => null);
    let error = `Permintaan gagal (HTTP ${response.status}).`;
    if (body && typeof body === "object" && "detail" in body) {
      const detail = (body as { detail?: unknown }).detail;
      if (typeof detail === "string") error = detail;
    }
    throw new Error(error);
  }
  return (await response.json()) as T;
}
