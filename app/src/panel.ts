// The search panel: it opens over whatever you're doing, finds the file, and gets out of the way.

import * as api from "./api";
import { IndexState } from "./api";
import { Finder } from "./finder";
import { t } from "./i18n";
import { row, Sheet, splitLabel } from "./results";
import { h, number } from "./ui";

export function statusLine(state: IndexState, files: number | null): { text: string; mood: "" | "working" | "waiting" } {
  if (state.waiting_for === "model") return { text: t("status.model"), mood: "waiting" };
  if (state.paused || state.waiting_for === "paused") return { text: t("status.paused"), mood: "waiting" };
  if (state.waiting_for === "battery") return { text: t("status.battery"), mood: "waiting" };
  if (state.waiting_for === "fullscreen" || state.waiting_for === "saver" || state.waiting_for === "load") return { text: t(`status.rest.${state.waiting_for}`), mood: "waiting" };
  if (state.running) {
    if (state.phase === "crawling") return { text: t("status.crawling"), mood: "working" };
    if (state.phase === "loading") return { text: t("status.loading"), mood: "working" };
    const key = state.phase === "deepening" ? "status.deepening" : "status.reading";
    return { text: t(key, { done: number(Math.min(state.done, state.total)), total: number(state.total) }), mood: "working" };
  }
  return { text: files === null ? t("status.upToDate") : t("status.files", { n: number(files) }), mood: "" };
}

export async function mountPanel(root: HTMLElement): Promise<void> {
  const input = h("input", { type: "text", placeholder: t("search.placeholder"), spellcheck: false, autocomplete: "off", "aria-label": t("search.placeholder") });
  const line = h("div.line", input);
  const filters = h("div.filters");
  const list = h("div.list", { role: "listbox", "aria-label": t("search.list") });
  const aside = h("aside.sheet");
  const tries = (["example.1", "example.2", "example.3", "example.4"] as const).map((key) => h("button", { type: "button", onclick: () => (finder.setQuery(t(key)), input.focus()) }, t(key)));
  const opening = h("section.opening");
  const status = h("div.status", h("span"));
  const hint = (keys: string[], label: string) => h("span", ...keys.map((key) => h("kbd", key)), label);
  const hints = h(
    "div.hints",
    hint(["Enter"], t("hint.open")),
    hint(["Ctrl", "Enter"], t("hint.reveal")),
    hint(["Space"], t("hint.preview")),
    hint(["Tab"], t("hint.similar")),
    hint(["Ctrl", "O"], t("hint.window")),
  );
  const frame = h("div.panel", line, opening, h("section.found", filters, list), aside, h("footer", status, hints));
  root.replaceChildren(frame);

  let hasFolders = (await api.getConfig()).roots.length > 0;
  let files: number | null = null;
  const showOpening = () =>
    opening.replaceChildren(
      ...(hasFolders
        ? [h("p", t("search.empty.body")), h("div.tries", ...tries)]
        : [h("p", t("search.empty.noFolders")), h("button.button.primary", { type: "button", onclick: () => void api.openMain("settings") }, t("search.empty.choose"))]),
    );
  showOpening();
  const finder: Finder = new Finder({
    searchbox: line,
    input,
    filters,
    results: list,
    sheet: new Sheet(aside, { similar: (hit) => finder.similarTo(hit) }),
    render: (hits) => {
      frame.dataset.view = hits.length ? "found" : "nothing";
      const tiles = hits.map(row);
      const strong = hits.filter((hit) => hit.strong).length;
      list.replaceChildren(
        ...(hits.length ? [] : [h("div.nothing", h("h2", t("search.nothing")), h("p", t("search.nothingHint")))]),
        ...tiles.flatMap((tile, index) => (index === strong && strong > 0 ? [splitLabel(t("search.weaker"), tiles.slice(strong)), tile.element] : [tile.element])),
      );
      list.scrollTop = 0;
      return tiles;
    },
    step: null,
    limit: 24,
    idle: () => (frame.dataset.view = "home"),
    onLeave: () => void api.hidePanel(),
  });
  finder.showIdle();

  window.addEventListener("keydown", (event) => {
    if (event.ctrlKey && (event.key === "o" || event.key === "O")) {
      event.preventDefault();
      void api.openMain("search", finder.query);
    } else if (event.key === "Escape" && document.activeElement !== input) {
      void api.hidePanel();
    } else if (document.activeElement !== input && !event.ctrlKey && !event.altKey && event.key.length === 1) {
      // Typing anywhere goes to the search box.
      input.focus();
    }
  });

  const showStatus = (state: IndexState) => {
    const line = statusLine(state, files);
    status.className = `status ${line.mood}`;
    status.lastElementChild!.textContent = line.text;
  };
  const refresh = async () => {
    try {
      const now = await api.status();
      files = now.counts.files;
      showStatus(now.index_state);
    } catch {
      /* the helper isn't up yet */
    }
  };
  api.on<IndexState>("index", showStatus);
  api.on("index-finished", () => {
    void refresh();
    if (finder.query || finder.example) void finder.run(false);
  });
  api.on<api.Config>("config", (settings) => {
    hasFolders = settings.roots.length > 0;
    showOpening();
  });
  api.on("panel-shown", () => {
    finder.focus();
    void refresh();
  });
  void refresh();
  finder.focus();
}
