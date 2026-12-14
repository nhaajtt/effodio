// Answers in your own words: a question gets the sentences of the person's own files that say it, exactly as written,
// each opened at its place. Nothing is composed. FFmpeg, where it is missing, is offered here too.

import * as api from "./api";
import { heading } from "./albums";
import { Hit } from "./api";
import { t } from "./i18n";
import { openHit, report } from "./results";
import { fileName, h, place, reason } from "./ui";
import { Kit, kitCard } from "./kits";
import type { Room } from "./window";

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

  body.replaceChildren(asking());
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
