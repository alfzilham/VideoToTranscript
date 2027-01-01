/** Missing downloads and the choice of processor. */
import { api, postJson, type SystemStatus } from "../models/api.ts";
import { formatBytes } from "../models/format.ts";
import { $, h, listRow, message, textButton } from "./dom.ts";

let timer: ReturnType<typeof setTimeout> | undefined;

const note = (text: string) => ($("setup-message").textContent = text);

function show(system: SystemStatus) {
  $("component-list").replaceChildren(
    ...system.components.map((c) => {
      const downloading = c.progress !== null;
      const detail = downloading
        ? `Mengunduh ${c.progress}% dari ${formatBytes(c.size)}`
        : c.present
          ? "Terpasang"
          : (c.error ?? `Belum ada · ${formatBytes(c.size)}`);
      const get = () => void api(`/api/system/components/${c.key}`, { method: "POST" }).then(() => setTimeout(load, 300));
      return listRow(c.label, detail, [c.present || downloading ? null : textButton("Unduh", get)]);
    }),
  );
  const select = $<HTMLSelectElement>("device");
  while (select.options.length > 2) select.remove(2);
  select.append(...system.gpus.map((g) => h("option", { value: String(g.index) }, g.name)));
  select.value = system.device;
  $("device-note").textContent = `Dipakai saat ini: ${system.selected}`;
  clearTimeout(timer);
  if (system.components.some((c) => c.progress !== null)) timer = setTimeout(load, 1000);
}

async function load() {
  try {
    show(await api<SystemStatus>("/api/system"));
  } catch {
    /* The panel stays as it was while the backend is unreachable. */
  }
}

export function startSetup() {
  $("device").addEventListener("change", async () => {
    try {
      show(await postJson<SystemStatus>("/api/system/device", { device: $<HTMLSelectElement>("device").value }));
    } catch (cause) {
      note(message(cause, "Pengaturan tidak dapat disimpan."));
    }
  });
  $("update-ytdlp").addEventListener("click", async () => {
    const button = $<HTMLButtonElement>("update-ytdlp");
    button.disabled = true;
    note("Memperbarui yt-dlp...");
    try {
      note((await api<{ message: string }>("/api/system/ytdlp/update", { method: "POST" })).message);
    } catch (cause) {
      note(message(cause, "yt-dlp tidak dapat diperbarui."));
    }
    button.disabled = false;
    void load();
  });
  void load();
}
