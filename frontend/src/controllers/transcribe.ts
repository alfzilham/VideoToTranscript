/** Behaviour of the transcription page. */
import { api, postJson, type HistoryItem, type Transcript, type TranscriptionStatus } from "../models/api.ts";
import { CLIP_ERROR, fileError, isYoutubeUrl, parseClip } from "../models/input.ts";
import { languageLabel } from "../models/languages.ts";
import { queueLabel, transcriptionState } from "../models/status.ts";
import { addToBatch, clearBatch, startBatch } from "./batch.ts";
import { $, fillLanguages, listRow, message, saveFile, setProgress, showError, store, textButton } from "./dom.ts";
import { poll } from "./poll.ts";
import { startSetup } from "./setup.ts";

const JOB_KEY = "vtt:transcription:jobId";

const form = $<HTMLFormElement>("source-form");
const url = $<HTMLInputElement>("youtube-url");
const picker = $<HTMLInputElement>("video-file");
const dropzone = $("dropzone");
const submit = $<HTMLButtonElement>("submit");
const tabs = [$<HTMLButtonElement>("tab-url"), $<HTMLButtonElement>("tab-upload")];

let mode: "url" | "upload" = "url";
let files: File[] = [];
let current: string | null = null;
let busy = false;
let result: Transcript | null = null;

function formError(text: string | null) {
  $("input-error").hidden = text === null;
  $("input-error").textContent = text === null ? "" : `[!] ${text}`;
  for (const input of [url, picker]) input.setAttribute("aria-invalid", String(text !== null));
}

function refresh() {
  for (const element of form.querySelectorAll<HTMLInputElement>("input, select")) element.disabled = busy;
  for (const tab of tabs) tab.disabled = busy;
  dropzone.classList.toggle("dropzone-disabled", busy);
  submit.disabled = busy || (mode === "url" ? !url.value.trim() : files.length === 0);
  submit.textContent = busy ? "Memproses..." : "Proses Video";
  $("cancel").hidden = current === null;
  $("empty-result").hidden = busy || result !== null || !$("error-box").hidden;
}

function setMode(next: "url" | "upload") {
  mode = next;
  formError(null);
  for (const tab of tabs) {
    const selected = tab.id === `tab-${mode}`;
    tab.setAttribute("aria-selected", String(selected));
    tab.tabIndex = selected ? 0 : -1;
    tab.classList.toggle("tab-active", selected);
  }
  $("panel-url").hidden = mode !== "url";
  $("panel-upload").hidden = mode !== "upload";
  refresh();
}

function chooseFiles(next: Iterable<File> | null | undefined) {
  const chosen = [...(next ?? [])];
  if (!chosen.length) return;
  const problems = chosen.map((f) => [f, fileError(f)] as const);
  files = problems.filter(([, problem]) => !problem).map(([f]) => f);
  const refused = problems.filter(([, problem]) => problem).map(([f, problem]) => (chosen.length > 1 ? `${f.name}: ${problem}` : problem));
  formError(refused.length ? refused.join(" ") : null);
  const size = files.reduce((total, f) => total + f.size, 0) / (1024 * 1024);
  $("file-name").textContent = files.length > 1 ? `${files.length} file` : (files[0]?.name ?? "Klik atau tarik satu atau beberapa file ke sini");
  $("file-note").textContent = files.length ? `${size.toFixed(2)} MB dipilih` : "MP4, MKV, MOV, WEBM, MP3, WAV";
  refresh();
}

function showResult(next: Transcript | null) {
  result = next;
  $("result-panel").hidden = next === null;
  if (!next) return;
  $("transcript").textContent = next.transcript || "[Tidak ada ucapan yang dikenali pada audio.]";
  $("copy").textContent = "Copy to Clipboard";
  for (const kind of ["srt", "vtt"]) {
    const link = $<HTMLAnchorElement>(`download-${kind}`);
    link.hidden = !next.job_id;
    link.href = `/api/result/${encodeURIComponent(next.job_id ?? "")}/${kind}`;
  }
  const words = next.word_timestamps_enabled ? next.words : undefined;
  $("download-words").hidden = !words;
  $("download-words").textContent = `Download word JSON (${words?.length ?? 0} words)`;
}

async function open(jobId: string) {
  try {
    const transcript = await api<Transcript>(`/api/result/${encodeURIComponent(jobId)}`);
    showResult({ ...transcript, job_id: jobId, status: "done" });
    refresh();
    $("result-panel").scrollIntoView();
  } catch (cause) {
    showError(message(cause, "Transcript tidak dapat dibuka."));
  }
}

async function remove(item: HistoryItem) {
  if (!confirm(`Hapus transcript "${item.filename_suggestion}"?`)) return;
  try {
    await api(`/api/jobs/${encodeURIComponent(item.job_id)}`, { method: "DELETE" });
    if (result?.job_id === item.job_id) showResult(null);
    refresh();
  } catch (cause) {
    showError(message(cause, "Transcript tidak dapat dihapus."));
  }
  await loadHistory();
}

async function loadHistory() {
  let items: HistoryItem[];
  try {
    items = await api<HistoryItem[]>("/api/history");
  } catch {
    return; // The list stays as it was while the backend is unreachable.
  }
  $("history-empty").hidden = items.length > 0;
  $("history-list").replaceChildren(
    ...items.map((item) =>
      listRow(item.filename_suggestion, `${item.model} · ${new Date(item.created_at * 1000).toLocaleString("id-ID")}`, [
        textButton("Lihat", () => void open(item.job_id)),
        textButton("Hapus", () => void remove(item)),
      ]),
    ),
  );
}

function finish(error: string | null) {
  busy = false;
  current = null;
  store.set(JOB_KEY, null);
  $("progress-panel").hidden = true;
  showError(error);
  refresh();
  void loadHistory();
}

function watch(jobId: string) {
  busy = true;
  current = jobId;
  $("progress-panel").hidden = false;
  refresh();
  const id = encodeURIComponent(jobId);
  poll({
    interval: 2000,
    read: () => api<TranscriptionStatus>(`/api/status/${id}`),
    handle: async (status) => {
      const state = transcriptionState(status.status);
      const percent = Math.min(100, Math.max(0, Math.round(status.progress ?? 0)));
      $("progress-label").textContent = queueLabel(state, status.queue_position);
      setProgress(percent, state.label);
      if (!state.terminal) return false;
      if (state.failure) {
        finish((status.status === "error" && status.error_message) || state.failure);
        return true;
      }
      const final = await api<Transcript>(`/api/result/${id}`);
      showResult({ ...final, job_id: jobId, status: "done" });
      finish(null);
      // A finished job keeps its bar, as before.
      $("progress-panel").hidden = false;
      return true;
    },
    fail: (cause) => finish(`Koneksi backend gagal: ${message(cause, "terputus")}`),
  });
}

async function send(event: Event) {
  event.preventDefault();
  if (busy) return;
  formError(null);
  const clip = parseClip($<HTMLInputElement>("clip-start").value, $<HTMLInputElement>("clip-end").value);
  if (!clip) return formError(CLIP_ERROR);
  if (mode === "url" && !isYoutubeUrl(url.value)) return formError("URL tidak valid. Gunakan tautan youtube.com atau youtu.be.");
  if (mode === "upload" && !files.length) return formError("Pilih file video atau audio terlebih dahulu.");
  const model = $<HTMLSelectElement>("whisper-model").value;
  const chosen = $<HTMLSelectElement>("transcription-language").value;
  const language = chosen === "auto" ? null : chosen;
  const words = $<HTMLInputElement>("word-timestamps").checked;

  const vad = $<HTMLInputElement>("skip-silence").checked;
  const subtitles = $<HTMLInputElement>("use-subtitles").checked;
  const upload = (source: File) => {
    const body = new FormData();
    body.append("file", source);
    body.append("model", model);
    if (language) body.append("language", language);
    body.append("word_timestamps", String(words));
    body.append("vad", String(vad));
    if (clip.start !== null) {
      body.append("start_seconds", String(clip.start));
      body.append("end_seconds", String(clip.end));
    }
    return api<{ job_id: string }>("/api/process/upload", { method: "POST", body });
  };

  showResult(null);
  showError(null);
  clearBatch();
  busy = true;
  $("progress-panel").hidden = false;
  $("progress-label").textContent = mode === "upload" ? "Mengunggah file..." : "Menyiapkan pekerjaan...";
  setProgress(0, "Menyiapkan");
  refresh();
  try {
    if (mode === "upload" && files.length > 1) {
      const refused: string[] = [];
      for (const source of files) {
        $("progress-label").textContent = `Mengunggah ${source.name}...`;
        try {
          addToBatch({ id: (await upload(source)).job_id, name: source.name });
        } catch (cause) {
          refused.push(`${source.name}: ${message(cause, "gagal diunggah")}`);
        }
      }
      return finish(refused.length ? refused.join(" ") : null);
    }
    const accepted =
      mode === "url"
        ? await postJson<{ job_id: string }>("/api/process/url", {
            url: url.value.trim(), model, language, word_timestamps: words, vad, subtitles,
            start_seconds: clip.start, end_seconds: clip.end,
          })
        : await upload(files[0]!);
    store.set(JOB_KEY, accepted.job_id);
    watch(accepted.job_id);
  } catch (cause) {
    finish(message(cause, "Gagal mengirim permintaan."));
  }
}

form.addEventListener("submit", (event) => void send(event));
url.addEventListener("input", () => {
  formError(null);
  refresh();
});
for (const tab of tabs) {
  tab.addEventListener("click", () => setMode(tab.id === "tab-url" ? "url" : "upload"));
  tab.addEventListener("keydown", (event) => {
    if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return;
    event.preventDefault();
    setMode(mode === "url" ? "upload" : "url");
    $(`tab-${mode}`).focus();
  });
}
picker.addEventListener("change", () => chooseFiles(picker.files));
dropzone.addEventListener("dragover", (event) => event.preventDefault());
dropzone.addEventListener("dragenter", (event) => {
  event.preventDefault();
  if (!busy) dropzone.classList.add("dropzone-active");
});
dropzone.addEventListener("dragleave", (event) => {
  event.preventDefault();
  dropzone.classList.remove("dropzone-active");
});
dropzone.addEventListener("drop", (event) => {
  event.preventDefault();
  dropzone.classList.remove("dropzone-active");
  if (!busy) chooseFiles(event.dataTransfer?.files);
});

$("copy").addEventListener("click", async () => {
  try {
    await navigator.clipboard.writeText(result!.transcript);
    $("copy").textContent = "Tersalin!";
  } catch {
    // The browser may disallow clipboard access on non-secure origins.
    alert("Tidak dapat menyalin otomatis. Pilih teks lalu salin secara manual.");
  }
});
$("download-text").addEventListener("click", () => saveFile(result!.filename_suggestion, result!.transcript, "text/plain;charset=utf-8"));
$("download-words").addEventListener("click", () => {
  const data = result!;
  const json = JSON.stringify(
    {
      job_id: data.job_id, status: data.status ?? "done", transcript: data.transcript, filename_suggestion: data.filename_suggestion,
      word_timestamps_enabled: true, word_timestamp_warnings: data.word_timestamp_warnings, words: data.words,
    },
    null,
    2,
  );
  saveFile(data.filename_suggestion.replace(/\.txt$/i, "-words.json"), json, "application/json;charset=utf-8");
});

$("cancel").addEventListener("click", async () => {
  if (!current) return;
  try {
    await api(`/api/jobs/${encodeURIComponent(current)}/cancel`, { method: "POST" });
  } catch (cause) {
    showError(message(cause, "Pekerjaan tidak dapat dibatalkan."));
  }
});

setMode("url");
startBatch({ show: (id) => void open(id), changed: () => void loadHistory() });
void loadHistory();
startSetup();
void fillLanguages($("transcription-language"), async () => (await api<{ languages: string[] }>("/api/transcription/languages")).languages, languageLabel);
const saved = store.get(JOB_KEY);
if (saved) watch(saved);
