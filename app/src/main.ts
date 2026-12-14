// One page, two faces: the search panel (`#panel`) and the window (`#main`).

import * as api from "./api";
import { setLanguage, t } from "./i18n";
import { mountLocked } from "./locked";
import { mountPanel } from "./panel";
import { applyAppearance } from "./ui";
import { mountWindow } from "./window";

async function start(): Promise<void> {
  const root = document.getElementById("app")!;
  const settings = await api.getConfig();
  setLanguage(settings.language);
  applyAppearance(settings.theme);
  matchMedia("(prefers-color-scheme: dark)").addEventListener("change", () =>
    api.getConfig().then((now) => applyAppearance(now.theme)),
  );
  api.on<api.Config>("config", (now) => {
    applyAppearance(now.theme);
    // The other window changed the language: this one follows.
    if (now.language !== settings.language) location.reload();
  });
  // The page is the app: no browser menu, no reload keys.
  window.addEventListener("contextmenu", (event) => {
    if (!(event.target instanceof HTMLInputElement || event.target instanceof HTMLTextAreaElement)) event.preventDefault();
  });
  let vault = await api.vaultState();
  if (vault.state === "open" && vault.locking) {
    // Another part of Effodio is locking the index (first start after an update): say so, then go on when it is done.
    const note = document.createElement("p");
    note.setAttribute("role", "status");
    note.textContent = t("status.locking");
    root.replaceChildren(note);
    while (vault.locking) {
      await new Promise((resolve) => setTimeout(resolve, 700));
      vault = await api.vaultState();
    }
    root.replaceChildren();
  }
  if (vault.state !== "open") {
    mountLocked(root, vault);
    return;
  }
  if (location.hash === "#panel") document.documentElement.dataset.face = "panel";
  if (location.hash === "#panel") await mountPanel(root);
  else await mountWindow(root);
}

void start();
