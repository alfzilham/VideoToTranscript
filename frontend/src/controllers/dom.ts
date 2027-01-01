/** Small helpers. Text from the server is only ever set as text, never as HTML. */
export function $<T extends HTMLElement = HTMLElement>(id: string): T {
  const element = document.getElementById(id);
  if (!element) throw new Error(`#${id} is missing`);
  return element as T;
}

export function h<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  attributes: Record<string, string> = {},
  ...children: (Node | string)[]
): HTMLElementTagNameMap[K] {
  const element = document.createElement(tag);
  for (const [name, value] of Object.entries(attributes)) element.setAttribute(name, value);
  element.append(...children);
  return element;
}

export function saveFile(name: string, content: string, type: string): void {
  const url = URL.createObjectURL(new Blob([content], { type }));
  const link = h("a", { href: url, download: name });
  document.body.append(link);
  link.click();
  link.remove();
  window.setTimeout(() => URL.revokeObjectURL(url), 1000);
}

export const message = (cause: unknown, fallback: string): string => (cause instanceof Error ? cause.message : fallback);

export function showError(text: string | null): void {
  $("error-box").hidden = text === null;
  $("error-text").textContent = text ?? "";
}

export function setProgress(percent: number | null, text: string): void {
  const fill = $("progress-fill");
  const track = $("progress-track");
  $("progress-value").textContent = percent === null ? "—" : `${percent}%`;
  fill.classList.toggle("progress-indeterminate", percent === null);
  fill.style.width = percent === null ? "" : `${percent}%`;
  if (percent === null) track.removeAttribute("aria-valuenow");
  else track.setAttribute("aria-valuenow", String(percent));
  track.setAttribute("aria-valuetext", percent === null ? text : `${percent}%`);
}

/** localStorage can be blocked; the page must work without it. */
export const store = {
  get(key: string): string | null {
    try {
      return window.localStorage.getItem(key);
    } catch {
      return null;
    }
  },
  set(key: string, value: string | null): void {
    try {
      if (value === null) window.localStorage.removeItem(key);
      else window.localStorage.setItem(key, value);
    } catch {
      /* Nothing to resume after a reload, that is all. */
    }
  },
};

export async function fillLanguages(select: HTMLSelectElement, read: () => Promise<string[]>, label: (code: string) => string): Promise<void> {
  const codes = await read().catch(() => ["en"]);
  select.append(...codes.map((code) => h("option", { value: code }, label(code))));
}

/** A row of a history or queue list with its actions. */
export function listRow(title: string, detail: string, actions: (Node | null)[]): HTMLLIElement {
  return h(
    "li",
    {},
    h("div", { class: "history-item-main" }, h("strong", {}, title), h("span", {}, detail)),
    h("div", { class: "history-actions" }, ...actions.filter((a): a is Node => a !== null)),
  );
}

export function textButton(text: string, run: () => void): HTMLButtonElement {
  const button = h("button", { class: "text-action", type: "button" }, text);
  button.addEventListener("click", run);
  return button;
}
