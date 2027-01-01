/** Behaviour of the downloader page. */
import { api, postJson, type DownloadFormat, type DownloadResult, type DownloadStatus, type Inspection } from "../models/api.ts";
import { formatBitrate, formatBytes, formatDuration, totalBitrate } from "../models/format.ts";
import { CLIP_ERROR, parseClip } from "../models/input.ts";
import { languageLabel } from "../models/languages.ts";
import { downloadState, queueLabel } from "../models/status.ts";
import { $, fillLanguages, h, message, saveFile, setProgress, showError, store, textButton } from "./dom.ts";
import { poll } from "./poll.ts";

const ACTIVE_KEY = "vtt:downloader:jobId";
const TRANSCRIPTION_KEY = "vtt:transcription:jobId";

const url = $<HTMLInputElement>("download-url");
const inspectButton = $<HTMLButtonElement>("inspect");
const downloadButton = $<HTMLButtonElement>("start-download");
const formats = $<HTMLFieldSetElement>("format-options");

let inspection: Inspection | null = null;
let formatId = "";
let jobId: string | null = null;
let result: DownloadResult | null = null;
let pending: "inspect" | "download" | null = null;

function refresh() {
  const active = jobId !== null;
  url.disabled = pending !== null || active;
  inspectButton.disabled = pending !== null || active || !url.value.trim();
  inspectButton.textContent = pending === "inspect" ? "Memeriksa…" : "Periksa Video";
  formats.disabled = active;
  downloadButton.disabled = active || pending !== null || !formatId;
  downloadButton.textContent = pending === "download" ? "Menyiapkan…" : "Download Video";
  $("cancel").hidden = !active;
  $("empty-result").hidden = !!result || active || !!inspection || !$("error-box").hidden;
}

function fail(text: string) {
  showError(text);
  refresh();
}

function option(format: DownloadFormat, duration: number | null): HTMLElement {
  const input = h("input", { type: "radio", name: "quality-select", value: format.format_id });
  input.checked = format.format_id === formatId;
  const bandwidth = format.manifest_bandwidth_bps != null ? ` · Bandwidth manifest: ${formatBitrate(format.manifest_bandwidth_bps)}` : "";
  const line = (text: string) => h("span", {}, text);
  const label = h(
    "label",
    { class: input.checked ? "format-option selected" : "format-option" },
    input,
    h(
      "span",
      { class: "format-option-content" },
      h("strong", {}, format.width && format.height ? `${format.width}×${format.height}` : format.label),
      line(`Codec video: ${format.video_codec || "Tidak tersedia"} · FPS native: ${format.fps == null ? "Tidak tersedia" : `${format.fps} FPS`}`),
      line(`Bitrate video: ${formatBitrate(format.video_bitrate_bps)}${bandwidth}`),
      line(
        `Estimasi bitrate total berkas: ${formatBitrate(totalBitrate(format.estimated_size_bytes, duration))} · Estimasi ukuran file: ${formatBytes(format.estimated_size_bytes)}`,
      ),
    ),
  );
  input.addEventListener("change", () => {
    formatId = format.format_id;
    for (const other of formats.querySelectorAll(".format-option")) other.classList.toggle("selected", other === label);
  });
  return label;
}

const RANKING: Record<string, string> = {
  youtube: "Rekomendasi YouTube diurutkan berdasarkan tinggi dimensi, FPS native, lalu estimasi ukuran file terbesar. Urutan ini bukan penilaian kualitas visual.",
  hls_dash: "Rekomendasi HLS/DASH diurutkan berdasarkan tinggi dimensi, FPS native, lalu bandwidth manifest atau representasi video yang dinyatakan sumber. Urutan ini bukan penilaian kualitas visual.",
};
const ORIGINAL_ONLY = "Rekomendasi memakai format original yang disediakan sumber. Urutan ini bukan penilaian kualitas visual.";

function showInspection(next: Inspection | null) {
  inspection = next;
  formatId = next?.recommended_format_id ?? next?.formats[0]?.format_id ?? "";
  $("inspection-panel").hidden = !next;
  if (!next) return;
  $("platform").textContent = `Platform: ${next.platform.replace("_", " ")}`;
  $("source-title").hidden = !next.title;
  $("source-title").textContent = next.title ?? "";
  const thumbnail = $<HTMLImageElement>("thumbnail");
  thumbnail.hidden = !next.thumbnail_url;
  if (next.thumbnail_url) thumbnail.src = next.thumbnail_url;
  else thumbnail.removeAttribute("src");
  $("duration").textContent = `Durasi: ${formatDuration(next.duration_seconds)}`;
  formats.hidden = next.formats.length === 0;
  $("format-list").replaceChildren(...next.formats.map((format) => option(format, next.duration_seconds)));
  $("ranking-note").textContent = `${RANKING[next.platform] ?? ORIGINAL_ONLY} Estimasi bitrate total dihitung dari estimasi ukuran dibagi durasi; bitrate video hanya ditampilkan bila sumber menyediakannya.`;
  $("source-message").hidden = !next.message;
  $("source-message").textContent = next.message ?? "";
  downloadButton.hidden = !next.download_available;
}

function showResult(next: DownloadResult | null) {
  result = next;
  $("download-result").hidden = !next;
  const preview = $<HTMLVideoElement>("preview");
  if (!next) {
    preview.removeAttribute("src");
    preview.load();
    return;
  }
  preview.src = next.preview_url;
  preview.setAttribute("aria-label", `Pratinjau ${next.filename}`);
  $<HTMLAnchorElement>("file-link").href = next.file_url;
  const unknown = "Tidak tersedia";
  const fields: [string, string][] = [
    ["Resolusi", next.width && next.height ? `${next.width} × ${next.height}` : unknown],
    ["Frame rate", next.fps ? `${next.fps} fps` : unknown],
    ["Video codec", next.video_codec || unknown],
    ["Audio codec", next.audio_codec || unknown],
    ["Bitrate video", formatBitrate(next.video_bitrate_bps)],
    ["Bitrate audio", formatBitrate(next.audio_bitrate_bps)],
    ["Container", next.container || unknown],
    ["Durasi", formatDuration(next.duration_seconds)],
    ["Ukuran file", formatBytes(next.file_size_bytes)],
    ["Metode", next.acquisition_method],
    ["Re-encode", next.reencoded ? "Ya" : "Tidak"],
    ["Full decode", next.full_decode_passed ? "PASS" : "FAIL"],
    ["SHA-256", next.sha256],
  ];
  $("quality").replaceChildren(...fields.map(([name, value]) => h("div", {}, h("dt", {}, name), h("dd", {}, value))));
}

function showProgress(status: DownloadStatus) {
  const state = downloadState(status.status);
  $("progress-panel").hidden = false;
  $("progress-label").textContent = queueLabel(state, status.queue_position);
  const percent = status.status === "muxing" ? (status.stage_progress ?? null) : status.progress;
  setProgress(status.status === "muxing" && percent === 0 ? null : percent, `${formatBytes(status.downloaded_bytes)} diunduh`);
  const speed = status.speed_bytes_per_second ? `${formatBytes(status.speed_bytes_per_second)}/s` : "Kecepatan tidak tersedia";
  const eta = status.eta_seconds === null ? "Sisa waktu tidak tersedia" : `${status.eta_seconds} dtk tersisa`;
  $("progress-detail").textContent = `${formatBytes(status.downloaded_bytes)} diunduh / ${formatBytes(status.total_bytes)} · ${speed} · ${eta}`;
}

function finish(error: string | null) {
  jobId = null;
  store.set(ACTIVE_KEY, null);
  showError(error);
  refresh();
  void loadHistory();
}

function watch(id: string) {
  jobId = id;
  $("progress-panel").hidden = false;
  refresh();
  const path = encodeURIComponent(id);
  poll({
    interval: 1000,
    read: () => api<DownloadStatus>(`/api/downloader/status/${path}`),
    handle: async (status) => {
      showProgress(status);
      const state = downloadState(status.status);
      if (!state.terminal) return false;
      if (state.failure) {
        $("progress-panel").hidden = true;
        finish((status.status === "error" && status.error_message) || state.failure);
        return true;
      }
      showResult(await api<DownloadResult>(`/api/downloader/result/${path}`));
      finish(null);
      return true;
    },
    fail: (cause) => {
      $("progress-panel").hidden = true;
      finish(`Status unduhan tidak dapat diperiksa: ${message(cause, "koneksi terputus")}`);
    },
  });
}

function reset() {
  showError(null);
  showResult(null);
  showInspection(null);
  $("progress-panel").hidden = true;
}

async function inspect(event: Event) {
  event.preventDefault();
  if (pending || jobId) return;
  reset();
  pending = "inspect";
  refresh();
  try {
    showInspection(await postJson<Inspection>("/api/downloader/inspect", { url: url.value.trim() }));
  } catch (cause) {
    showError(message(cause, "Gagal memeriksa URL."));
  }
  pending = null;
  refresh();
}

async function start() {
  if (!inspection || !formatId || jobId || pending) return;
  pending = "download";
  showError(null);
  showResult(null);
  refresh();
  try {
    const accepted = await postJson<{ job_id: string }>("/api/downloader/download", {
      inspection_id: inspection.inspection_id, format_id: formatId,
    });
    store.set(ACTIVE_KEY, accepted.job_id);
    pending = null;
    watch(accepted.job_id);
  } catch (cause) {
    pending = null;
    fail(message(cause, "Unduhan tidak dapat dimulai."));
  }
}

async function transcribe(id: string) {
  showError(null);
  const clip = parseClip($<HTMLInputElement>("send-clip-start").value, $<HTMLInputElement>("send-clip-end").value);
  if (!clip) return fail(CLIP_ERROR);
  const language = $<HTMLSelectElement>("transcript-language").value;
  try {
    const accepted = await postJson<{ job_id: string }>(`/api/downloader/transcribe/${encodeURIComponent(id)}`, {
      model: $<HTMLSelectElement>("transcript-model").value,
      language: language === "auto" ? null : language,
      word_timestamps: $<HTMLInputElement>("transcript-words").checked,
      vad: $<HTMLInputElement>("transcript-vad").checked,
      ...(clip.start !== null ? { start_seconds: clip.start, end_seconds: clip.end } : {}),
    });
    store.set(TRANSCRIPTION_KEY, accepted.job_id);
    window.location.assign("/");
  } catch (cause) {
    fail(message(cause, "Transkripsi tidak dapat dimulai."));
  }
}

async function remove(item: DownloadResult) {
  if (!confirm(`Hapus "${item.filename}" dari perangkat ini?`)) return;
  try {
    await api(`/api/downloader/history/${encodeURIComponent(item.job_id)}`, { method: "DELETE" });
    if (result?.job_id === item.job_id) {
      showResult(null);
      $("progress-panel").hidden = true;
    }
    refresh();
  } catch (cause) {
    fail(message(cause, "Unduhan tidak dapat dihapus."));
  }
  await loadHistory();
}

async function loadHistory() {
  let items: DownloadResult[];
  try {
    items = await api<DownloadResult[]>("/api/downloader/history");
  } catch {
    return; // The panel stays as it was while the backend is unreachable.
  }
  $("history-empty").hidden = items.length > 0;
  $("history-list").replaceChildren(
    ...items.map((item) => {
      const button = h("button", { class: "text-action", type: "button" }, "Transkripkan");
      button.addEventListener("click", () => void transcribe(item.job_id));
      const size = item.width && item.height ? `${item.width} × ${item.height}` : "Resolusi tidak tersedia";
      return h(
        "li",
        {},
        h(
          "div",
          { class: "history-item-main" },
          h("strong", {}, item.title || item.filename),
          h("span", {}, `${item.platform} · ${size} · ${formatBytes(item.file_size_bytes)}`),
          h("time", { datetime: item.completed_at }, new Date(item.completed_at).toLocaleString("id-ID")),
        ),
        h("div", { class: "history-actions" }, h("a", { class: "text-action", href: item.file_url }, "Unduh"), button, textButton("Hapus", () => void remove(item))),
      );
    }),
  );
}

$("source-form").addEventListener("submit", (event) => void inspect(event));
url.addEventListener("input", refresh);
downloadButton.addEventListener("click", () => void start());
$("cancel").addEventListener("click", async () => {
  if (!jobId) return;
  try {
    await api(`/api/downloader/cancel/${encodeURIComponent(jobId)}`, { method: "POST" });
  } catch (cause) {
    showError(message(cause, "Unduhan tidak dapat dibatalkan."));
  }
});
$("download-metadata").addEventListener("click", async () => {
  try {
    const data = await api<DownloadResult>(`/api/downloader/metadata/${encodeURIComponent(result!.job_id)}`);
    saveFile(`${data.filename.replace(/\.[^.]+$/, "")}-metadata.json`, JSON.stringify(data, null, 2), "application/json");
  } catch (cause) {
    fail(message(cause, "Metadata tidak dapat diunduh."));
  }
});
$("send-to-transcript").addEventListener("click", () => void transcribe(result!.job_id));
$("another").addEventListener("click", () => {
  url.value = "";
  reset();
  refresh();
});
$("refresh-history").addEventListener("click", () => void loadHistory());

refresh();
void loadHistory();
void fillLanguages($("transcript-language"), async () => (await api<{ languages: string[] }>("/api/transcription/languages")).languages, languageLabel);
const saved = store.get(ACTIVE_KEY);
if (saved) watch(saved);
