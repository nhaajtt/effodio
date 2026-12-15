// Small pieces the pages share: building elements, icons and formatting.

import { Hit } from "./api";
import { locale, t, type Key } from "./i18n";

type Child = Node | string | null | undefined | false;
type Props = Record<string, unknown>;

/** `h("div.row.active", { title: "…", onclick }, child, …)` */
export function h<K extends keyof HTMLElementTagNameMap>(
  spec: K | `${K}.${string}`,
  props?: Props | Child,
  ...children: Child[]
): HTMLElementTagNameMap[K] {
  const [tag, ...classes] = (spec as string).split(".");
  const element = document.createElement(tag) as HTMLElementTagNameMap[K];
  if (classes.length) element.className = classes.join(" ");
  let rest = children;
  if (props instanceof Node || typeof props === "string" || props === null || props === undefined || props === false) {
    rest = [props as Child, ...children];
  } else {
    for (const [name, value] of Object.entries(props)) {
      if (value === undefined || value === null || value === false) continue;
      if (name.startsWith("on") && typeof value === "function") {
        element.addEventListener(name.slice(2), value as EventListener);
      } else if (name === "style" && typeof value === "object") {
        Object.assign(element.style, value);
      } else if (name in element && name !== "list") {
        (element as unknown as Props)[name] = value;
      } else {
        element.setAttribute(name, value === true ? "" : String(value));
      }
    }
  }
  for (const child of rest) {
    if (child === null || child === undefined || child === false) continue;
    element.append(child);
  }
  return element;
}

const paths: Record<string, string> = {
  pencil: '<path d="m5 19 1-4L16.500 4.500l3 3L9 18Z"/>',
  settings: '<path d="M4 7.500h9M19 7.500h1M4 16.500h1M11 16.500h9"/><circle cx="16" cy="7.500" r="2.500"/><circle cx="8" cy="16.500" r="2.500"/>',
  close: '<path d="m6 6 12 12M18 6 6 18"/>',
  minimize: '<path d="M6 12h12"/>',
  maximize: '<path d="M6.500 6.500h11v11h-11Z"/>',
  next: '<path d="m9 5.500 6.500 6.500L9 18.500"/>',
  previous: '<path d="m15 5.500-6.500 6.500L15 18.500"/>',
  check: '<path d="m5 12.500 4.500 4.500L19 7.500"/>',
};

export function icon(name: string, size = 18): SVGElement {
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("width", String(size));
  svg.setAttribute("height", String(size));
  svg.setAttribute("fill", "none");
  svg.setAttribute("stroke", "currentColor");
  svg.setAttribute("stroke-width", "1.700");
  svg.setAttribute("stroke-linecap", "square");
  svg.setAttribute("stroke-linejoin", "miter");
  svg.setAttribute("aria-hidden", "true");
  svg.classList.add("icon");
  svg.innerHTML = paths[name] ?? "";
  return svg;
}

export function escapeHtml(text: string): string {
  return text.replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]!);
}

/** An excerpt with its matches (wrapped in « » by the engine) marked. */
export function marked(excerpt: string): string {
  return escapeHtml(excerpt).replace(/«/g, "<mark>").replace(/»/g, "</mark>");
}

/** Words that only hold a sentence together: marking them says nothing. */
const LINKING = new Set("the an of to in on at is are was and or what where when who how for by it that this with about from".split(" "));

/** `text` with every one of the query's words marked, for a preview of a whole passage. */
export function markWords(text: string, query: string): string {
  const words = Array.from(new Set(fold(query).split(/[^\p{L}\p{N}]+/u).filter((word) => word.length >= 2 && !LINKING.has(word))));
  if (!words.length) return escapeHtml(text);
  const folded = fold(text);
  if (folded.length !== text.length) return escapeHtml(text);
  const spans: [number, number][] = [];
  const pattern = /[\p{L}\p{N}]+/gu;
  for (let match = pattern.exec(folded); match; match = pattern.exec(folded)) {
    if (words.some((word) => match![0] === word || (word.length >= 3 && match![0].startsWith(word)))) {
      spans.push([match.index, match.index + match[0].length]);
    }
  }
  let out = "";
  let cursor = 0;
  for (const [start, end] of spans) {
    out += escapeHtml(text.slice(cursor, start)) + "<mark>" + escapeHtml(text.slice(start, end)) + "</mark>";
    cursor = end;
  }
  return out + escapeHtml(text.slice(cursor));
}

/** Lowercase, without accents: as the engine matches words. */
export function fold(text: string): string {
  return text.normalize("NFD").replace(/\p{M}/gu, "").replace(/[đĐ]/g, "d").toLowerCase().normalize("NFC");
}

export function fileName(path: string): string {
  return path.slice(Math.max(path.lastIndexOf("\\"), path.lastIndexOf("/")) + 1);
}

/** The folder a file is in, shortened to its last two parts. */
export function folderOf(path: string): string {
  const parts = path.split(/[\\/]/).slice(0, -1);
  return parts.length <= 2 ? parts.join(" › ") : "… › " + parts.slice(-2).join(" › ");
}

export function clock(seconds: number): string {
  const whole = Math.max(0, Math.floor(seconds));
  const hours = Math.floor(whole / 3600);
  const minutes = Math.floor((whole % 3600) / 60);
  const rest = String(whole % 60).padStart(2, "0");
  return hours > 0 ? `${hours}:${String(minutes).padStart(2, "0")}:${rest}` : `${minutes}:${rest}`;
}

export function bytes(size: number): string {
  if (size < 1024) return `${size} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let value = size / 1024;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${value >= 100 ? value.toFixed(0) : value.toFixed(1)} ${units[unit]}`;
}

export function day(seconds: number): string {
  return new Date(seconds * 1000).toLocaleDateString(locale === "vi" ? "vi-VN" : undefined, {
    year: "numeric",
    month: "short",
    day: "numeric",
  });
}

export function duration(seconds: number): string {
  if (seconds < 90) return t("time.seconds", { n: Math.max(1, Math.round(seconds)) });
  if (seconds < 3600) return t("time.minutes", { n: Math.round(seconds / 60) });
  const hours = Math.floor(seconds / 3600);
  const minutes = Math.round((seconds % 3600) / 60);
  return minutes ? t("time.hm", { h: hours, m: minutes }) : t("time.hours", { n: hours });
}

export const number = (value: number) => value.toLocaleString(locale === "vi" ? "vi-VN" : undefined);

/** Where in the file a hit points: "Page 3", "at 1:24". */
export function place(hit: Hit): string | null {
  if (hit.loc === null) return null;
  if (hit.segment_kind === "page") {
    const total = Number(hit.info.pages);
    return total > 1 ? t("place.pageOf", { n: hit.loc, total }) : null;
  }
  if (hit.segment_kind === "sound" || hit.segment_kind === "frame") return t("place.at", { time: clock(hit.loc) });
  if (hit.segment_kind === "chunk" && Number(hit.info.passages) > 1) return t("place.passage", { n: hit.loc });
  return null;
}

/** Why a result is there, in plain words: the words of the question it has, whether its meaning is close, and the
 *  filters it passed. No number: every part is something the person can check in the passage. */
export function reason(hit: Hit): string {
  const why = hit.why;
  if (!why) return "";
  const quoted = why.words.slice(0, 5).map((word) => `“${word}”`).join(", ");
  const parts: string[] = [];
  if (hit.segment_kind === "ocr" && why.words.length) parts.push(t("why.textHas", { words: quoted }));
  else if (why.words.length && why.meaning) parts.push(t("why.bothHas", { words: quoted }));
  else if (why.words.length) parts.push(t("why.hasWords", { words: quoted }));
  else if (why.name) parts.push(t("why.name"));
  else if (why.meaning) parts.push(t("why.meaningOnly"));
  if (why.filters.length) {
    const label = (filter: [string, string]) => {
      const [kind, value] = filter;
      if (kind === "after" || kind === "before") return t(kind === "after" ? "why.after" : "why.before", { day: day(Number(value)) });
      return t(`why.filter.${kind}` as Key, { value });
    };
    parts.push(t("why.filters", { list: why.filters.map(label).join(", ") }));
  }
  return parts.join(" ");
}

/** Runs `run` after `wait` ms without another call. */
export function debounce<A extends unknown[]>(run: (...args: A) => void, wait: number): (...args: A) => void {
  let timer = 0;
  return (...args: A) => {
    clearTimeout(timer);
    timer = window.setTimeout(() => run(...args), wait);
  };
}

export function toast(message: string, stay = 1600): void {
  document.querySelector(".toast")?.remove();
  const element = h("div.toast", { role: "status" }, message);
  document.body.append(element);
  setTimeout(() => element.classList.add("leaving"), stay);
  setTimeout(() => element.remove(), stay + 400);
}

/** Does it now if the person has the window before them, or as soon as they do: Effodio may start hidden with Windows. */
export function whenSeen(action: () => void): void {
  if (document.hasFocus()) action();
  else window.addEventListener("focus", action, { once: true });
}

export function applyAppearance(theme: string): void {
  const dark = theme === "dark" || (theme === "system" && matchMedia("(prefers-color-scheme: dark)").matches);
  document.documentElement.dataset.theme = dark ? "dark" : "light";
}
