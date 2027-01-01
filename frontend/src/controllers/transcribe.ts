/** Behaviour of the transcription page. */
import { api, postJson, type Transcript, type TranscriptionStatus } from "../models/api.ts";
import { CLIP_ERROR, fileError, isYoutubeUrl, parseClip } from "../models/input.ts";
import { languageLabel } from "../models/languages.ts";
import { transcriptionState } from "../models/status.ts";
import { $, fillLanguages, message, saveFile, setProgress, showError, store } from "./dom.ts";
import { poll } from "./poll.ts";

const JOB_KEY = "vtt:transcription:jobId";

const form = $<HTMLFormElement>("source-form");
const url = $<HTMLInputElement>("youtube-url");
const picker = $<HTMLInputElement>("video-file");
const dropzone = $("dropzone");
const submit = $<HTMLButtonElement>("submit");
const tabs = [$<HTMLButtonElement>("tab-url"), $<HTMLButtonElement>("tab-upload")];

let mode: "url" | "upload" = "url";
let file: File | null = null;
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
  submit.disabled = busy || (mode === "url" ? !url.value.trim() : !file);
  submit.textContent = busy ? "Memproses..." : "Proses Video";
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

function chooseFile(next: File | null | undefined) {
  if (!next) return;
  const problem = fileError(next);
  formError(problem);
  file = problem ? null : next;
  $("file-name").textContent = file?.name ?? "Klik atau tarik file ke sini";
  $("file-note").textContent = file ? `${(file.size / (1024 * 1024)).toFixed(2)} MB dipilih` : "MP4, MKV, MOV, WEBM, MP3, WAV";
  refresh();
}

function showResult(next: Transcript | null) {
  result = next;
  $("result-panel").hidden = next === null;
  if (!next) return;
  $("transcript").textContent = next.transcript || "[Tidak ada ucapan yang dikenali pada audio.]";
  $("copy").textContent = "Copy to Clipboard";
  const words = next.word_timestamps_enabled ? next.words : undefined;
  $("download-words").hidden = !words;
  $("download-words").textContent = `Download word JSON (${words?.length ?? 0} words)`;
}

function finish(error: string | null) {
  busy = false;
  store.set(JOB_KEY, null);
  $("progress-panel").hidden = true;
  showError(error);
  refresh();
}

function watch(jobId: string) {
  busy = true;
  $("progress-panel").hidden = false;
  refresh();
  const id = encodeURIComponent(jobId);
  poll({
    interval: 2000,
    read: () => api<TranscriptionStatus>(`/api/status/${id}`),
    handle: async (status) => {
      const state = transcriptionState(status.status);
      const percent = Math.min(100, Math.max(0, Math.round(status.progress ?? 0)));
      $("progress-label").textContent = state.label;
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
  if (mode === "upload" && !file) return formError("Pilih file video atau audio terlebih dahulu.");
  const model = $<HTMLSelectElement>("whisper-model").value;
  const chosen = $<HTMLSelectElement>("transcription-language").value;
  const language = chosen === "auto" ? null : chosen;
  const words = $<HTMLInputElement>("word-timestamps").checked;

  showResult(null);
  showError(null);
  busy = true;
  $("progress-panel").hidden = false;
  $("progress-label").textContent = mode === "upload" ? "Mengunggah file..." : "Menyiapkan pekerjaan...";
  setProgress(0, "Menyiapkan");
  refresh();
  try {
    let accepted: { job_id: string };
    if (mode === "url") {
      accepted = await postJson("/api/process/url", {
        url: url.value.trim(), model, language, word_timestamps: words, start_seconds: clip.start, end_seconds: clip.end,
      });
    } else {
      const body = new FormData();
      body.append("file", file!);
      body.append("model", model);
      if (language) body.append("language", language);
      body.append("word_timestamps", String(words));
      if (clip.start !== null) {
        body.append("start_seconds", String(clip.start));
        body.append("end_seconds", String(clip.end));
      }
      accepted = await api("/api/process/upload", { method: "POST", body });
    }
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
picker.addEventListener("change", () => chooseFile(picker.files?.[0]));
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
  if (!busy) chooseFile(event.dataTransfer?.files[0]);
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

setMode("url");
void fillLanguages($("transcription-language"), async () => (await api<{ languages: string[] }>("/api/transcription/languages")).languages, languageLabel);
const saved = store.get(JOB_KEY);
if (saved) watch(saved);
