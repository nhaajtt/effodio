// The albums that make themselves, and the thread from one file through the others.

import * as api from "./api";
import { Hit } from "./api";
import { locale, t } from "./i18n";
import { asHit, FileLike, report, tileOf, Wall } from "./results";
import { bytes, fileName, folderOf, h } from "./ui";
import type { Room } from "./window";

export const weight = (files: FileLike[]) => bytes(files.reduce((sum, file) => sum + file.size, 0));

/** A page's heading. */
export const heading = (title: string, body: string) => h("header.heading", h("h1", title), h("p", body));
export const empty = (text: string) => h("div.nothing", h("h2", text));

const monthYear = (seconds: number) => new Date(seconds * 1000).toLocaleDateString(locale, { month: "long", year: "numeric" });
/** The folder's own name, from the trail `folderOf` writes. */
export const lastFolder = (trail: string) => trail.split(/[›/]/).pop()!.trim() || trail;

export async function mountAlbums(room: Room): Promise<void> {
  const body = h("div.albums");
  room.content.replaceChildren(h("div.scroll", heading(t("albums.title"), t("albums.body")), body));
  let albums: { name: { en: string; vi: string } | null; files: FileLike[] }[] = [];
  try {
    albums = (await api.ask<{ albums: typeof albums }>({ op: "albums" })).albums;
  } catch (error) {
    report(error);
  }
  if (!albums.length) {
    body.replaceChildren(empty(t("albums.none")));
    return;
  }
  // Two groups about the same subject are one album.
  const byName = new Map<string, (typeof albums)[number]>();
  for (const album of albums) {
    const one = album.name && byName.get(album.name.en);
    if (one) one.files = [...one.files, ...album.files].sort((a, b) => a.modified - b.modified);
    else byName.set(album.name?.en ?? `#${byName.size}`, album);
  }
  body.replaceChildren(
    ...[...byName.values()].map((album) => {
      const from = monthYear(album.files[0].modified);
      const to = monthYear(album.files[album.files.length - 1].modified);
      // Most of an album usually sits in one folder: that says more than the subject alone.
      const folders = new Map<string, number>();
      for (const file of album.files) folders.set(folderOf(file.path), (folders.get(folderOf(file.path)) ?? 0) + 1);
      const [folder, inFolder] = [...folders].sort((a, b) => b[1] - a[1])[0];
      const name = lastFolder(folder);
      const subject = album.name ? album.name[locale === "vi" ? "vi" : "en"] : t("albums.unnamed");
      const place = inFolder * 2 > album.files.length && !/^\d+$/.test(name) ? name : null;
      const look = { height: (_: number, width: number) => Math.max(120, Math.min(210, width * 0.16)), rows: 1 as number | undefined };
      const wall = new Wall(look);
      const tiles = album.files.map((file) => tileOf(asHit(file), { sub: "", label: null, onclick: () => room.look(asHit(file)) }));
      const all = h("button.plain", { type: "button" }, t("albums.all", { n: album.files.length }));
      all.addEventListener("click", () => {
        look.rows = look.rows ? undefined : 1;
        all.textContent = look.rows ? t("albums.all", { n: album.files.length }) : t("albums.less");
        wall.set(tiles);
      });
      wall.set(tiles);
      requestAnimationFrame(() => (all.hidden = wall.shown >= tiles.length));
      return h("section.album", h("header", h("h2", subject), h("p", [place, from === to ? from : `${from} – ${to}`].filter(Boolean).join(", ")), all), wall.element);
    }),
  );
}

/** The thread from a file: the files about the same thing, the nearest the largest. */
export async function mountThread(room: Room, hit: Hit, back: () => void): Promise<void> {
  const body = h("div");
  room.content.replaceChildren(
    h("div.scroll", h("button.plain", { type: "button", onclick: back }, t("thread.back")), heading(t("thread.title", { name: fileName(hit.path) }), t("thread.body")), body),
  );
  let thread: (FileLike & { nearness?: number })[] = [];
  try {
    thread = (await api.ask<{ thread: typeof thread }>({ op: "thread", file: hit.file })).thread;
  } catch (error) {
    report(error);
  }
  if (thread.length < 2) {
    body.replaceChildren(empty(t("thread.none")));
    return;
  }
  const wall = new Wall({ hero: true, height: (row) => [230, 170, 130][Math.min(row, 2)] });
  body.replaceChildren(wall.element);
  wall.set(
    thread.map((file, index) =>
      tileOf(asHit(file), {
        side: 512,
        label: null,
        sub: index ? t("thread.near", { n: Math.round((file.nearness ?? 0) * 100) }) : folderOf(file.path),
        onclick: () => room.look(asHit(file)),
      }),
    ),
  );
}
