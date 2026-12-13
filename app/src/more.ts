// Smaller ways into a search: the months it falls in, the folder a file belongs in, and a pad to draw on.

import * as api from "./api";
import { SearchResult } from "./api";
import { lastFolder } from "./albums";
import { locale, t } from "./i18n";
import { report } from "./results";
import { folderOf, h, icon } from "./ui";

/** The months (or years) a search's results fall in, as bars. Clicking one narrows the search to it. */
export function timeline(result: SearchResult | null, pick: (after: string, before: string) => void): HTMLElement | null {
  const hits = result?.hits.filter((hit) => hit.strong && hit.modified > 0) ?? [];
  if (hits.length < 6) return null;
  const month = (seconds: number) => {
    const date = new Date(seconds * 1000);
    return date.getFullYear() * 12 + date.getMonth();
  };
  const all = hits.map((hit) => month(hit.modified));
  const [first, last] = [Math.min(...all), Math.max(...all)];
  if (first === last) return null;
  // Past three years of months there are too many bars to read: by year then.
  const step = last - first >= 36 ? 12 : 1;
  const start = Math.floor(first / step) * step;
  const counts = new Map<number, number>();
  for (const one of all) counts.set(Math.floor(one / step) * step, (counts.get(Math.floor(one / step) * step) ?? 0) + 1);
  const most = Math.max(...counts.values());
  const two = (value: number) => String(value).padStart(2, "0");
  const bars: HTMLElement[] = [];
  for (let at = start; at <= last; at += step) {
    const count = counts.get(at) ?? 0;
    const year = Math.floor(at / 12);
    const label = step === 12 ? String(year) : new Date(year, at % 12, 1).toLocaleDateString(locale, { month: "short", year: "2-digit" });
    const bar = h("button", { type: "button", title: `${label}: ${count}`, disabled: count === 0 }, h("i", { style: { height: `${count ? 18 + (count / most) * 82 : 4}%` } }), h("span", label));
    bar.addEventListener("click", () => pick(`${year}-${two((at % 12) + 1)}`, `${year}-${two(step === 12 ? 12 : (at % 12) + 1)}`));
    bars.push(bar);
  }
  return h("div.timeline", ...bars);
}

/** For a search by example: the folder most of the nearest files live in. */
export function belongs(result: SearchResult | null): HTMLElement | null {
  const hits = result?.hits.filter((hit) => hit.strong).slice(0, 24) ?? [];
  if (hits.length < 3) return null;
  const votes = new Map<string, { weight: number; count: number; path: string }>();
  hits.forEach((hit, rank) => {
    const folder = folderOf(hit.path);
    const vote = votes.get(folder) ?? { weight: 0, count: 0, path: hit.path };
    vote.weight += 1 / (rank + 2);
    vote.count++;
    votes.set(folder, vote);
  });
  const [folder, vote] = [...votes].sort((a, b) => b[1].weight - a[1].weight)[0];
  if (vote.count < 2) return null;
  return h(
    "button.button",
    { type: "button", title: folder, onclick: () => void api.reveal(vote.path).catch(report) },
    t("belongs.label", { folder: lastFolder(folder), n: vote.count }),
  );
}

/** A pad to draw on; `done` gets the drawing as a PNG file's path. */
export function sketchPad(done: (path: string) => void): void {
  const canvas = h("canvas", { width: 560, height: 400 });
  const pen = canvas.getContext("2d")!;
  const wipe = () => {
    pen.fillStyle = "#fff";
    pen.fillRect(0, 0, canvas.width, canvas.height);
  };
  wipe();
  pen.lineWidth = 5;
  pen.lineCap = "round";
  pen.lineJoin = "round";
  pen.strokeStyle = "#111";
  let drawing = false;
  let drawn = false;
  const at = (event: PointerEvent) => {
    const box = canvas.getBoundingClientRect();
    return [((event.clientX - box.left) / box.width) * canvas.width, ((event.clientY - box.top) / box.height) * canvas.height] as const;
  };
  canvas.addEventListener("pointerdown", (event) => {
    drawing = true;
    drawn = true;
    canvas.setPointerCapture(event.pointerId);
    pen.beginPath();
    pen.moveTo(...at(event));
  });
  canvas.addEventListener("pointermove", (event) => {
    if (!drawing) return;
    pen.lineTo(...at(event));
    pen.stroke();
  });
  canvas.addEventListener("pointerup", () => (drawing = false));
  const colours = ["#111111", "#d3302f", "#f0a400", "#1f9254", "#0b53f5", "#8a5a3c"].map((colour) => {
    const dot = h("button.ink", { type: "button", style: { background: colour }, "aria-label": colour });
    dot.addEventListener("click", () => (pen.strokeStyle = colour));
    return dot;
  });
  const close = () => {
    veil.remove();
    window.removeEventListener("keydown", leave, true);
  };
  const leave = (event: KeyboardEvent) => {
    if (event.key !== "Escape") return;
    event.stopPropagation();
    close();
  };
  window.addEventListener("keydown", leave, true);
  const find = h("button.button.primary", { type: "button" }, t("sketch.find"));
  find.addEventListener("click", () => {
    if (!drawn) return;
    canvas.toBlob(async (blob) => {
      if (!blob) return;
      try {
        done(await api.saveExample(new Uint8Array(await blob.arrayBuffer()), "png"));
        close();
      } catch (error) {
        report(error);
      }
    }, "image/png");
  });
  const pad = h(
    "div.sketch",
    h("header", h("h2", t("sketch.title")), h("button.shut", { type: "button", onclick: close, title: t("action.close"), "aria-label": t("action.close") }, icon("close", 18))),
    canvas,
    h("footer", ...colours, h("span.grow"), h("button.button", { type: "button", onclick: () => (wipe(), (drawn = false)) }, t("sketch.clear")), find),
  );
  const veil = h("div.veil", pad);
  veil.addEventListener("pointerdown", (event) => {
    if (event.target === veil) close();
  });
  document.body.append(veil);
}
