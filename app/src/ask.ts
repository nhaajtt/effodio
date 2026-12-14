// Answers in your own words: a question gets the sentences of the person's own files that say it, exactly as written,
// each opened at its place. Nothing is composed. Also where the downloads-on-request are switched on: the one that
// listens to recordings, and FFmpeg.

import * as api from "./api";
import { heading } from "./albums";
import { Hit } from "./api";
import { t } from "./i18n";
import { openHit, report } from "./results";
import { fileName, h, place, reason } from "./ui";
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
function kitCard(name: "speech" | "media", title: string, body: string, ready: () => HTMLElement | null): HTMLElement {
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

interface Said {
  text: string;
  before: string | null;
  after: string | null;
  hit: Hit;
}

/** One answer: the sentence as written, marked, with the sentences around it, and where it is. */
function saying(one: Said): HTMLElement {
  const where = [fileName(one.hit.path), place(one.hit)].filter(Boolean).join(", ");
  const why = reason(one.hit);
  const open = h("button.button.primary", { type: "button", onclick: () => void openHit(one.hit).catch(report) }, t("answers.open"));
  return h(
    "article.said",
    h(
      "p.answer",
      one.before ? h("span.around", `${one.before} `) : "",
      h("mark", one.text),
      one.after ? h("span.around", ` ${one.after}`) : "",
    ),
    h("p.took", where),
    why ? h("p.why", why) : "",
    open,
  );
}

export async function mountAsk({ content }: Room): Promise<void> {
  const body = h("div.asking");
  content.replaceChildren(h("div.scroll", heading(t("ask.title"), t("ask.body")), body));

  const asking = () => {
    const input = h("input", { type: "text", placeholder: t("ask.placeholder"), spellcheck: false, "aria-label": t("ask.title") });
    const go = h("button.button.primary", { type: "button" }, t("ask.go"));
    const out = h("div.ask-out", { role: "status" }, h("p.took", t("ask.hint")));
    const run = async () => {
      const question = input.value.trim();
      if (!question || go.disabled) return;
      go.disabled = true;
      out.replaceChildren(h("div.thinking", h("div.meter.endless", h("i")), h("p", t("ask.thinking"))));
      try {
        const result = await api.ask<{ answers: Said[]; nothing: boolean }>({ op: "answers", q: question });
        if (result.nothing || !result.answers.length) {
          out.replaceChildren(h("p.answer", t("ask.nothing")), h("p.took", t("ask.nothing.why")));
          return;
        }
        out.replaceChildren(...result.answers.map(saying));
      } catch (error) {
        out.replaceChildren(h("p.wrong", t("ask.failed")));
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
    asking(),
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
