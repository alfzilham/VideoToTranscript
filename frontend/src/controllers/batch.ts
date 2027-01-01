/** Several uploaded files: each is its own job in the queue. */
import { api, type TranscriptionStatus } from "../models/api.ts";
import { queueLabel, transcriptionState } from "../models/status.ts";
import { $, listRow, message, store, textButton } from "./dom.ts";
import { poll } from "./poll.ts";

const KEY = "vtt:transcription:batch";

interface Entry {
  id: string;
  name: string;
}

let entries: Entry[] = [];
const text = new Map<string, string>();
const finished = new Map<string, boolean>();
let stop = () => {};
let actions = { show: (_id: string) => {}, changed: () => {} };

function render() {
  $("batch-panel").hidden = entries.length === 0;
  $("batch-list").replaceChildren(
    ...entries.map(({ id, name }) => {
      const over = finished.has(id);
      return listRow(name, text.get(id) ?? "Menunggu antrean...", [
        finished.get(id) ? textButton("Lihat", () => actions.show(id)) : null,
        over ? null : textButton("Batalkan", () => void api(`/api/jobs/${encodeURIComponent(id)}/cancel`, { method: "POST" }).catch(() => {})),
      ]);
    }),
  );
}

async function readAll(): Promise<number> {
  for (const { id } of entries) {
    if (finished.has(id)) continue;
    const status = await api<TranscriptionStatus>(`/api/status/${encodeURIComponent(id)}`).catch((cause: unknown) => {
      // A job that no longer exists is over; anything else is a connection problem.
      if (message(cause, "").includes("tidak ditemukan")) return null;
      throw cause;
    });
    if (!status) {
      finished.set(id, false);
      text.set(id, "Tidak ditemukan");
      continue;
    }
    const state = transcriptionState(status.status);
    const label = queueLabel(state, status.queue_position);
    const percent = state.terminal ? "" : ` ${Math.round(status.progress ?? 0)}%`;
    text.set(id, status.status === "error" ? (status.error_message ?? label) : label + percent);
    if (state.terminal) {
      finished.set(id, status.status === "done");
      actions.changed();
    }
  }
  render();
  return entries.length - finished.size;
}

function watch() {
  stop();
  render();
  stop = poll({ interval: 2000, read: readAll, handle: async (open) => open === 0, fail: () => {} });
}

export function addToBatch(entry: Entry) {
  entries.push(entry);
  store.set(KEY, JSON.stringify(entries));
  watch();
}

export function clearBatch() {
  stop();
  entries = [];
  text.clear();
  finished.clear();
  store.set(KEY, null);
  render();
}

export function startBatch(handlers: typeof actions) {
  actions = handlers;
  try {
    const saved: unknown = JSON.parse(store.get(KEY) ?? "[]");
    if (Array.isArray(saved)) entries = saved as Entry[];
  } catch {
    entries = [];
  }
  if (entries.length) watch();
}
