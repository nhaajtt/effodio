// Tidying up: the same thing more than once, and what could probably go. It only ever suggests.

import * as api from "./api";
import { empty, heading, weight } from "./albums";
import { t } from "./i18n";
import { asHit, FileLike, report, tileOf, Wall } from "./results";
import { bytes, fileName, folderOf, h } from "./ui";
import type { Room } from "./window";

/** What the suggested picture lacks that another picture of the group still has (date, camera, place), and where it is. */
interface Loses {
  what: string[];
  file: number;
}

interface Heap {
  name: string;
  groups: { files: FileLike[]; keep?: number; why?: string[]; loses?: Loses; note: string }[];
}

const joined = (items: string[]): string => (items.length > 1 ? `${items.slice(0, -1).join(", ")} ${t("best.and")} ${items[items.length - 1]}` : (items[0] ?? ""));

/** The reasons for a suggestion in words: what is better, and what the picture still knows that another one lost. */
const reasons = (codes: string[]): string => {
  const kept = codes.filter((code) => code.startsWith("keeps-")).map((code) => t(`best.kept.${code.slice(6)}` as "best.kept.taken"));
  const rest = codes.filter((code) => !code.startsWith("keeps-")).map((code) => t(`best.${code}` as "best.larger"));
  if (kept.length) rest.push(t("best.keeps", { what: joined(kept) }));
  return rest.join(", ");
};

export async function mountTidy(room: Room, copiesFirst: boolean): Promise<void> {
  const tabs = h("div.kinds");
  const body = h("div.heaps");
  room.content.replaceChildren(h("div.scroll", heading(t("tidy.title"), t("tidy.body")), tabs, body));
  const [copies, found] = await Promise.all([
    api.ask<{ groups: { files: FileLike[]; keep: number; why: string[]; loses?: Loses }[] }>({ op: "duplicates" }).catch((error) => (report(error), { groups: [] as { files: FileLike[]; keep: number; why: string[]; loses?: Loses }[] })),
    api.ask<{ heaps: { name: string; files: FileLike[] }[]; bursts: { keep: number; why: string[]; loses?: Loses; files: FileLike[] }[] }>({ op: "tidy" }).catch((error) => (report(error), { heaps: [], bursts: [] })),
  ]);
  const heaps: Heap[] = [];
  if (copies.groups.length) {
    heaps.push({
      name: t("nav.duplicates"),
      groups: copies.groups.map(({ files, keep, why, loses }) => {
        const same = files.every((file) => file.size === files[0].size);
        return { files, keep, why, loses, note: `${same ? t("dupes.exact") : t("dupes.near")}, ${t("dupes.spare", { size: bytes(files.reduce((sum, file) => sum + file.size, 0) - (files.find((file) => file.file === keep) ?? files[0]).size) })}` };
      }),
    });
  }
  if (found.bursts.length) heaps.push({ name: t("tidy.burst"), groups: found.bursts.map((burst) => ({ files: burst.files, keep: burst.keep, why: burst.why, loses: burst.loses, note: t("tidy.files", { n: burst.files.length }) })) });
  for (const heap of found.heaps) heaps.push({ name: t(`tidy.${heap.name}` as "tidy.blurry"), groups: [{ files: heap.files, note: `${t("tidy.files", { n: heap.files.length })}, ${weight(heap.files)}` }] });
  if (!heaps.length) {
    body.replaceChildren(empty(t("tidy.none")));
    return;
  }
  const open = (heap: Heap) => {
    heaps.forEach((other, index) => tabs.children[index].setAttribute("aria-pressed", String(other === heap)));
    body.replaceChildren(
      ...heap.groups.map((group) => {
        const section = h("section.heap");
        const draw = () => {
          const wall = new Wall({ height: () => (heap.groups.length > 1 ? 150 : 170) });
          wall.set(
            group.files.map((file) =>
              tileOf(asHit(file), { label: file.file === group.keep ? t("tidy.keep") : null, sub: `${bytes(file.size)}, ${folderOf(file.path)}`, onclick: () => room.look(asHit(file)) }),
            ),
          );
          const parts: (string | HTMLElement)[] = [h("p", group.note)];
          if (group.keep !== undefined) {
            parts.push(h("p.why", group.why ? `${t("best.keep")} ${reasons(group.why)}.` : t("best.chosen")));
            // The suggested picture is better, but deleting the other one would lose what only it still knows.
            const holder = group.loses && group.files.find((file) => file.file === group.loses?.file);
            if (group.loses && holder && group.why) parts.push(h("p.why", t("best.loses", { name: fileName(holder.path), what: joined(group.loses.what.map((code) => t(`best.kept.${code}` as "best.kept.taken"))) })));
            // The pick is only a suggestion: any file of the group can be the one to keep.
            const pick = h("select", { "aria-label": t("best.change"), onchange: () => { group.keep = Number(pick.value); group.why = undefined; draw(); } },
              ...group.files.map((file) => h("option", { value: String(file.file), selected: file.file === group.keep }, `${fileName(file.path)} (${bytes(file.size)})`)),
            ) as HTMLSelectElement;
            parts.push(h("label.change", t("best.change"), pick));
          }
          section.replaceChildren(...parts, wall.element);
        };
        draw();
        return section;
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
