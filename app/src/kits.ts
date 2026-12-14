// Downloads that are only fetched when the person asks for them: a card shows what the download is for and how big it is,
// the progress while it comes, and what to do once it has arrived.

import * as api from "./api";
import { t } from "./i18n";
import { report } from "./results";
import { h } from "./ui";

export interface Kit {
  ready: boolean;
  getting: boolean;
  done: number;
  total: number;
  error: string | null;
}

const megabytes = (bytes: number) => Math.round(bytes / 2 ** 20);

/** A card for something that needs a download first. `ready` draws what's there once it has arrived. */
export function kitCard(name: "speech" | "media", title: string, body: string, ready: () => HTMLElement | null): HTMLElement {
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

/** The switch for listening to recordings and videos, shown once its download is there. */
export function listening(): HTMLElement {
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
}
