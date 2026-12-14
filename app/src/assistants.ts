// Assistants: other programs on this computer that the person lets search and read some folders. The page says what they
// will see, for how long and how to end it before the button is there. The key is shown once, kept only in this page, and
// wiped when the person says so or leaves; no other program's settings file is ever written from here.

import * as api from "./api";
import { Assistant, Entry, daysFrom, daysLeft, endDate, entryParts, recordOf, settingsText, stateOf } from "./assistants-text";
import { locale, t } from "./i18n";
import { report } from "./results";
import { toggle } from "./settings";
import { h, toast } from "./ui";

const now = () => Math.floor(Date.now() / 1000);
const day = (seconds: number) => new Date(seconds * 1000).toLocaleDateString(locale === "vi" ? "vi-VN" : undefined, { dateStyle: "long" });

/** One element that keeps its own state, so the page around it can be drawn again without losing a key being shown. */
export function assistantsParts(): HTMLElement[] {
  const form = { name: "", folders: [] as string[], days: "7" };
  const root = h("div.assistants");
  let list: Assistant[] = [];
  let log: Entry[] = [];
  let shown: { name: string; text: string; secret: string } | null = null;
  let watching: MutationObserver | null = null;

  const wipe = () => {
    shown = null;
    watching?.disconnect();
    watching = null;
  };
  const watch = () => {
    watching?.disconnect();
    // Leaving the page takes this element out of the document: the key goes with it.
    watching = new MutationObserver(() => {
      if (!root.isConnected) {
        wipe();
        root.replaceChildren();
      }
    });
    watching.observe(document.body, { childList: true, subtree: true });
  };

  const load = async () => {
    try {
      [list, log] = await Promise.all([
        api.assistantsList().then((found) => found),
        api.assistantLog().then((found) => found),
      ]);
    } catch (error) {
      report(error);
    }
    draw();
  };

  const copy = (text: string) => navigator.clipboard.writeText(text).then(() => toast(t("action.copied")), report);

  const explain = h(
    "div.as-explain",
    h("p", t("as.body")),
    h("h3", t("as.sees.title")),
    h("p", t("as.sees")),
    h("p", t("as.cannot")),
    h("p", t("as.leaves")),
    h("h3", t("as.ends.title")),
    h("p", t("as.ends")),
  );

  const revealCard = () => {
    if (!shown) return null;
    const card = h("div.as-secret", { role: "status" });
    card.append(
      h("h3", t("as.shown.title", { name: shown.name })),
      h("p", t("as.shown.once")),
      h("code.as-key", shown.secret),
      h("div.as-buttons",
        h("button.button.primary", { type: "button", onclick: () => void copy(shown?.secret ?? "") }, t("as.copyKey")),
        h("button.button", { type: "button", onclick: () => void copy(shown?.text ?? "") }, t("as.copySettings")),
      ),
      h("p", t("as.settings.body")),
      h("button.button", { type: "button", onclick: () => { wipe(); draw(); } }, t("as.done")),
    );
    return card;
  };

  const formBlock = () => {
    const name = h("input", { type: "text", maxLength: 60, value: form.name, "aria-label": t("as.name"), placeholder: t("as.name.hint") });
    const days = h("input", { type: "text", inputMode: "numeric", value: form.days, "aria-label": t("as.days"), size: 4 });
    const summary = h("p.as-summary", { role: "status" });
    const give = h("button.button.primary", { type: "button" }, t("as.give"));
    const problem = h("p.as-problem", { role: "alert" });
    const folders = h("div.folder-list");
    const refresh = () => {
      form.name = name.value;
      form.days = days.value;
      const n = daysFrom(days.value);
      const ready = form.name.trim().length > 0 && form.folders.length > 0 && n !== null;
      summary.textContent = ready
        ? t("as.summary", { name: form.name.trim(), folders: form.folders.length, date: day(endDate(now(), n)), days: n })
        : t("as.summary.empty");
      problem.textContent = days.value && n === null ? t("as.error.days") : "";
      give.toggleAttribute("disabled", !ready);
    };
    const drawFolders = () => {
      folders.replaceChildren(
        ...(form.folders.length
          ? form.folders.map((path) =>
              h("div.folder", h("span", { title: path }, path),
                h("button.plain", { type: "button", onclick: () => { form.folders = form.folders.filter((p) => p !== path); drawFolders(); refresh(); } }, t("settings.folders.remove"))))
          : [h("p", t("as.none"))]),
      );
    };
    name.addEventListener("input", refresh);
    days.addEventListener("input", refresh);
    give.addEventListener("click", async () => {
      const n = daysFrom(days.value);
      if (n === null) return;
      give.setAttribute("disabled", "");
      try {
        const made = await api.assistantAdd(form.name.trim(), form.folders, n);
        shown = { name: form.name.trim(), secret: made.secret, text: settingsText(made.program, made.id, made.secret, form.name.trim()) };
        form.name = "";
        form.folders = [];
        form.days = "7";
        watch();
      } catch (error) {
        problem.textContent = String(error).replace(/^Error: /, "");
        give.removeAttribute("disabled");
        return;
      }
      await load();
    });
    const pick = h("button.button", { type: "button", onclick: async () => {
      const picked = await api.pickFolders();
      for (const path of picked) if (!form.folders.some((p) => p.toLowerCase() === path.toLowerCase())) form.folders.push(path);
      drawFolders();
      refresh();
    } }, t("as.pick"));
    drawFolders();
    refresh();
    return h("div.as-form",
      h("h3", t("as.add")),
      h("label.as-field", h("span", t("as.name")), name),
      h("div.as-field", h("span", t("as.folders")), folders, pick),
      h("label.as-field", h("span", t("as.days")), days),
      summary, problem, give);
  };

  const rows = () => {
    if (!list.length) return [h("p", t("as.empty"))];
    return list.map((assistant) => {
      const state = stateOf(assistant, now());
      const left = daysLeft(assistant.expires, now());
      const status =
        state === "ended" ? t("as.ended") : state === "off" ? t("as.off") : left === 1 ? t("as.ends1") : t("as.endsN", { n: left });
      const mine = recordOf(log, assistant.name);
      const shown = mine.slice(0, 8);
      const lines = mine.length
        ? shown.map((entry) => {
            const p = entryParts(entry);
            const what = p.turnedAway
              ? t("as.turned", { why: p.turnedAway === "too many requests" ? t("as.reason.rate") : t("as.reason.off") })
              : p.got === 0 ? t("as.got0") : p.got === 1 ? t("as.got1") : t("as.gotN", { n: p.got });
            const asked = p.asked ? t("as.asked", { asked: p.asked }) : p.tool;
            return h("li", h("time", new Date(entry.at * 1000).toLocaleString(locale === "vi" ? "vi-VN" : undefined)), ` ${asked}, ${what}`);
          })
        : [h("li", t("as.record.empty"))];
      if (mine.length > shown.length) lines.push(h("li.as-more", t("as.record.more", { shown: shown.length, n: mine.length })));
      return h("div.as-row",
        h("div.as-head",
          h("div", h("strong", assistant.name), h("small", status)),
          state === "ended" ? null : toggle(assistant.enabled, (on) => void api.assistantSet(assistant.id, on ? "on" : "off").then(load, (error) => { report(error); void load(); }), t("as.switch", { name: assistant.name })),
          h("button.plain", { type: "button", onclick: () => void api.assistantSet(assistant.id, "remove").then(load, report) }, t("as.remove"))),
        h("small", assistant.folders.join("  ·  ")),
        h("details", h("summary", t("as.record", { n: mine.length })), h("ul.as-record", ...lines)));
    });
  };

  const draw = () => {
    root.replaceChildren(
      explain,
      ...[revealCard()].filter((card): card is HTMLDivElement => card !== null),
      h("h3", t("as.list")),
      ...rows(),
      ...(log.length ? [h("button.plain", { type: "button", onclick: () => void api.assistantClearLog().then(load, report) }, t("as.clear"))] : []),
      formBlock(),
    );
  };

  draw();
  void load();
  return [root];
}
