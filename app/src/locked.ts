// What the window shows when the key to the index can't be had: why, and the way on.

import * as api from "./api";
import { t } from "./i18n";
import { h, toast } from "./ui";

export function mountLocked(root: HTMLElement, vault: api.VaultState): void {
  const lost = vault.state === "lost";
  const act = h("button.primary", { type: "button" }, lost ? t("locked.lost.start") : t("locked.retry.again"));
  act.addEventListener("click", async () => {
    act.disabled = true;
    try {
      // Starting over restarts the app; trying again asks the key once more.
      if (lost) await api.vaultStartOver();
      else {
        await api.vaultRetry();
        location.reload();
      }
    } catch (error) {
      act.disabled = false;
      toast(String(error));
    }
  });
  root.replaceChildren(
    h(
      "main.locked",
      h("h1", lost ? t("locked.lost.title") : t("locked.retry.title")),
      h("p", lost ? t("locked.lost.body") : t("locked.retry.body")),
      vault.message ? h("p.why", t("locked.why", { message: vault.message })) : null,
      act,
    ),
  );
}
