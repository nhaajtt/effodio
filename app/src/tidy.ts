// Tidying up: the same thing more than once, and what could probably go. It only ever suggests.

import * as api from "./api";
import { empty, heading, weight } from "./albums";
import { t } from "./i18n";
import { asHit, FileLike, report, tileOf, Wall } from "./results";
import { bytes, folderOf, h } from "./ui";
import type { Room } from "./window";

interface Heap {
  name: string;
  groups: { files: FileLike[]; keep?: number; note: string }[];
}

export async function mountTidy(room: Room, copiesFirst: boolean): Promise<void> {
  const tabs = h("div.kinds");
  const body = h("div.heaps");
  room.content.replaceChildren(h("div.scroll", heading(t("tidy.title"), t("tidy.body")), tabs, body));
  const [copies, found] = await Promise.all([
    api.ask<{ groups: FileLike[][] }>({ op: "duplicates" }).catch((error) => (report(error), { groups: [] as FileLike[][] })),
    api.ask<{ heaps: { name: string; files: FileLike[] }[]; bursts: { keep: number; files: FileLike[] }[] }>({ op: "tidy" }).catch((error) => (report(error), { heaps: [], bursts: [] })),
  ]);
  const heaps: Heap[] = [];
  if (copies.groups.length) {
    heaps.push({
      name: t("nav.duplicates"),
      groups: copies.groups.map((files) => {
        const same = files.every((file) => file.size === files[0].size);
        return { files, note: `${same ? t("dupes.exact") : t("dupes.near")}, ${t("dupes.spare", { size: bytes(files.reduce((sum, file) => sum + file.size, 0) - Math.max(...files.map((file) => file.size))) })}` };
      }),
    });
  }
  if (found.bursts.length) heaps.push({ name: t("tidy.burst"), groups: found.bursts.map((burst) => ({ files: burst.files, keep: burst.keep, note: t("tidy.files", { n: burst.files.length }) })) });
  for (const heap of found.heaps) heaps.push({ name: t(`tidy.${heap.name}` as "tidy.blurry"), groups: [{ files: heap.files, note: `${t("tidy.files", { n: heap.files.length })}, ${weight(heap.files)}` }] });
  if (!heaps.length) {
    body.replaceChildren(empty(t("tidy.none")));
    return;
  }
  const open = (heap: Heap) => {
    heaps.forEach((other, index) => tabs.children[index].setAttribute("aria-pressed", String(other === heap)));
    body.replaceChildren(
      ...heap.groups.map((group) => {
        const wall = new Wall({ height: () => (heap.groups.length > 1 ? 150 : 170) });
        wall.set(
          group.files.map((file) =>
            tileOf(asHit(file), { label: file.file === group.keep ? t("tidy.keep") : null, sub: `${bytes(file.size)}, ${folderOf(file.path)}`, onclick: () => room.look(asHit(file)) }),
          ),
        );
        return h("section.heap", h("p", group.note), wall.element);
      }),
    );
  };
  tabs.replaceChildren(
    ...heaps.map((heap) =>
      h("button", { type: "button", onclick: () => open(heap) }, heap.name, h("i", String(heap.groups.length > 1 ? heap.groups.length : heap.groups[0].files.length))),
    ),
  );
  open(heaps[copiesFirst ? 0 : Math.min(0, heaps.length - 1)]);
}
