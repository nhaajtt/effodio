// The map: the space itself, with every file beside what it resembles. The field draws it; this names its parts and
// says which kinds of file are on it.

import * as api from "./api";
import { Kind } from "./api";
import { empty, lastFolder } from "./albums";
import { locale, t } from "./i18n";
import type { Room } from "./window";
import { folderOf, h } from "./ui";

export async function mountMap({ content, field }: Room): Promise<void> {
  const kinds: Kind[] = ["image", "screenshot", "pdf", "doc", "audio", "video"];
  const placed = field?.tiles.filter((tile) => !tile.unplaced) ?? [];
  const there = kinds.filter((kind) => placed.some((tile) => tile.kind === kind));
  if (!field || placed.length < 3) {
    content.replaceChildren(empty(t("map.empty")));
    return;
  }
  field.hidden.clear();
  const names = h("div.names");
  const legend = h(
    "div.kinds",
    ...there.map((kind) => {
      const button = h("button", { type: "button", "aria-pressed": "true" }, t(`kind.${kind}`), h("i", String(placed.filter((tile) => tile.kind === kind).length)));
      button.addEventListener("click", () => {
        const on = field.hidden.delete(kind) || !field.hidden.add(kind);
        button.setAttribute("aria-pressed", String(on));
        field.nudge();
      });
      return button;
    }),
  );
  content.replaceChildren(h("header.heading", h("h1", t("map.title")), there.length > 1 ? legend : null), names, h("p.hint", t("map.hint")));

  // What the parts are about: the albums know. Where they don't, the folder most of a cluster sits in.
  const labels: { name: string; files: number[] }[] = [];
  const albums = await api
    .ask<{ albums: { name: { en: string; vi: string } | null; files: { file: number }[] }[] }>({ op: "albums" })
    .catch(() => ({ albums: [] }));
  for (const album of albums.albums) if (album.name) labels.push({ name: album.name[locale === "vi" ? "vi" : "en"], files: album.files.map((file) => file.file) });
  const folders = new Map<string, number[]>();
  for (const tile of placed) {
    if (tile.kind === "image" || tile.kind === "video") continue;
    const folder = lastFolder(folderOf(tile.path));
    folders.set(folder, [...(folders.get(folder) ?? []), tile.file]);
  }
  for (const [name, files] of folders) if (files.length > 2 && !/^\d+$/.test(name)) labels.push({ name, files });
  if (!names.isConnected) return;
  labels.sort((a, b) => b.files.length - a.files.length);
  // A name stands once, on the largest of the parts it fits.
  const once = labels.filter((label, index) => labels.findIndex((other) => other.name === label.name) === index);
  field.labels = once.slice(0, 40).map(({ name, files }) => ({ files, element: names.appendChild(h("span", name)) }));
  field.nudge();
}
