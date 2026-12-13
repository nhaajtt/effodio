// Ask your files: a question answered from what the files say, by a language model on this computer, with its
// sources. Also where the two downloads-on-request are switched on: that model, and the one that listens to recordings.

import * as api from "./api";
import { heading } from "./albums";
import { Hit } from "./api";
import { locale, t } from "./i18n";
import { openHit, report, tileOf, Wall } from "./results";
import { escapeHtml, h } from "./ui";
import type { Room } from "./window";

interface Kit {
  ready: boolean;
  getting: boolean;
  done: number;
  total: number;
  error: string | null;
}

const megabytes = (bytes: number) => Math.round(bytes / 2 ** 20);

/** A card for something that needs a download first. `ready` draws what's there once it has arrived. */
function kitCard(name: "speech" | "answers" | "media", title: string, body: string, ready: () => HTMLElement | null): HTMLElement {
  const slot = h("div.kit-slot");
  const card = h("section.offer", h("h2", title), h("p", body), slot);
  let timer = 0;
  const draw = async () => {
    const kit = (await api.ask<Record<string, Kit>>({ op: "kits" }))[name];
    if (!card.isConnected && timer) {
      clearInterval(timer);
      return;
    }
    if (kit.ready) {
      clearInterval(timer);
      timer = 0;
      // Once the answers kit is there, the line about its download has nothing left to say.
      if (name === "answers") card.classList.add("ready");
      slot.replaceChildren(ready() ?? "");
    } else if (kit.getting) {
      const share = kit.total ? (kit.done / kit.total) * 100 : 0;
      slot.replaceChildren(h("div.meter", h("i", { style: { width: `${share}%` } })), h("p", t("kit.getting", { done: megabytes(kit.done), total: megabytes(kit.total) })));
      if (!timer) timer = window.setInterval(() => void draw().catch(() => {}), 1500);
    } else {
      clearInterval(timer);
      timer = 0;
      const get = h("button.button.primary", { type: "button" }, t("kit.get"));
      get.addEventListener("click", () => api.ask({ op: "kit_get", kit: name }).then(draw, report));
      slot.replaceChildren(get, kit.error ? h("p.wrong", t("kit.failed", { error: kit.error })) : "");
    }
  };
  draw().catch(report);
  return card;
}

/** The answer's text, with each [n] a button that points at its source. */
function answerText(text: string, pick: (index: number) => void): HTMLElement {
  const block = h("div.answer");
  block.innerHTML = escapeHtml(text)
    .replace(/\*\*(.+?)\*\*/g, "<b>$1</b>")
    .replace(/\[(\d+(?:\s*,\s*\d+)*)\]/g, (_, list: string) => list.split(",").map((one) => `<button class="cite" data-source="${one.trim()}">${one.trim()}</button>`).join(""))
    .replace(/\n/g, "<br>");
  block.addEventListener("click", (event) => {
    const source = (event.target as HTMLElement).closest<HTMLElement>(".cite")?.dataset.source;
    if (source) pick(Number(source) - 1);
  });
  return block;
}

export async function mountAsk({ content }: Room): Promise<void> {
  const body = h("div.asking");
  content.replaceChildren(h("div.scroll", heading(t("ask.title"), t("ask.body")), body));

  const asking = () => {
    const input = h("input", { type: "text", placeholder: t("ask.placeholder"), spellcheck: false });
    const go = h("button.button.primary", { type: "button" }, t("ask.go"));
    const out = h("div.ask-out");
    const run = async () => {
      const question = input.value.trim();
      if (!question || go.disabled) return;
      go.disabled = true;
      out.replaceChildren(h("div.thinking", h("div.meter.endless", h("i")), h("p", t("ask.thinking"))));
      try {
        const result = await api.ask<{ answer: string | null; sources: Hit[]; seconds: number }>({ op: "ask_files", q: question, language: locale });
        if (!result.answer) {
          out.replaceChildren(h("p.answer", t("ask.nothing")));
          return;
        }
        // A source opens at its page or its second, where the answer came from.
        const tiles = result.sources.map((hit, index) => tileOf(hit, { side: 512, label: String(index + 1), onclick: () => void openHit(hit).catch(report) }));
        const flash = (index: number) => {
          const tile = tiles[index]?.element;
          if (!tile) return;
          tile.scrollIntoView({ block: "nearest", behavior: "smooth" });
          tile.focus({ preventScroll: true });
        };
        const wall = new Wall({ height: () => 180 });
        out.replaceChildren(answerText(result.answer, flash), h("p.took", t("ask.took", { s: Math.round(result.seconds), n: result.sources.length })), wall.element);
        wall.set(tiles);
      } catch (error) {
        out.replaceChildren();
        report(error);
      } finally {
        go.disabled = false;
      }
    };
    go.addEventListener("click", () => void run());
    input.addEventListener("keydown", (event) => {
      event.stopPropagation();
      if (event.key === "Enter") void run();
    });
    setTimeout(() => input.focus(), 50);
    return h("div", h("div.question", input, go), out);
  };

  const listening = () => {
    const toggle = h("button.button", { type: "button" });
    const show = async () => {
      const on = !!(await api.getConfig()).speech;
      toggle.textContent = on ? t("kit.turnOff") : t("kit.turnOn");
      toggle.classList.toggle("primary", !on);
    };
    toggle.addEventListener("click", async () => {
      const settings = await api.getConfig();
      await api.setConfig({ ...settings, speech: !settings.speech });
      if (!settings.speech) await api.indexNow();
      await show();
    });
    void show();
    return toggle;
  };

  body.replaceChildren(
    kitCard("answers", t("ask.title"), t("kit.answers"), asking),
    kitCard("speech", t("kit.speech.title"), t("kit.speech"), listening),
  );
  // FFmpeg, only where it's missing.
  const kits = await api.ask<Record<string, Kit>>({ op: "kits" }).catch(() => null);
  if (kits && !kits.media.ready) {
    const card = kitCard("media", t("kit.media.title"), t("kit.media"), () => {
      void api.indexNow();
      return h("p", t("kit.media.ready"));
    });
    body.prepend(card);
  }
}
