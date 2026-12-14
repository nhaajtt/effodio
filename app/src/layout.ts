// The map's geometry, apart from its drawing so that it can be tested: where a point of the map lies on the screen, how
// large its card may be so that no card lies on another, and how much room the edges of the window need so that no card
// is cut. The field draws what this says.

/** The map is wider than it is high, as the window is. */
export const WIDE = 1.5;
/** The most a card may be stretched either way (see `ratioOf`). */
const LONGEST = Math.sqrt(2.4);
/** Air kept between two cards, and between a card and the edge of the window. */
const GAP = 6;
const EDGE = 14;
/** Room above the map (the heading) and below it (the hint). */
const TOP = 100;
const BOTTOM = 62;
/** The smallest a card is made, however crowded: only a very full map shows cards that touch. */
export const LEAST = 12;

export interface Dot {
  hx: number;
  hy: number;
  /** Width over height of the card. */
  ratio: number;
}

export interface Geometry {
  /** Pixels per unit of `hx` and of `hy`, at zoom 1. */
  wide: number;
  tall: number;
  /** The long side of a card at zoom 1 before it is made to fit among the others. */
  base: number;
  /** The largest long side each dot's card may have at zoom 1 so that it touches no other card. */
  fit: number[];
}

const clamp = (value: number, low: number, high: number) => Math.min(high, Math.max(low, value));

/** The long side a card is given when the map is not crowded. */
export function baseSide(room: number, height: number, placed: number): number {
  return clamp(Math.sqrt((room * height) / Math.max(1, placed)) * 0.6, 13, 96);
}

/** The vertical middle of the map: the heading takes more of the window than the hint does. */
export const middleOf = (height: number): number => (TOP + (height - BOTTOM)) / 2;

/**
 * Lays the map out for a window `room` wide and `height` high at zoom 1: the points are spread so that the cards at
 * their largest (`base`) lie wholly inside the window, then each card's largest size is worked out from its nearest
 * neighbours by the cards' own rectangles, not by the distance of their middles.
 */
export function geometry(dots: Dot[], room: number, height: number): Geometry {
  const base = baseSide(room, height, dots.length);
  // The room a card at its largest takes on each side of its middle.
  const side = (ratio: number): [number, number] => [(base * Math.sqrt(ratio)) / 2, base / Math.sqrt(ratio) / 2];
  let [halfW, halfH] = [(base * LONGEST) / 2, (base * LONGEST) / 2];
  if (dots.length) [halfW, halfH] = [Math.max(...dots.map((dot) => side(dot.ratio)[0])), Math.max(...dots.map((dot) => side(dot.ratio)[1]))];
  const across = Math.max(20, (room - 2 * EDGE) / 2 - halfW) / WIDE;
  const down = Math.max(20, (height - TOP - BOTTOM) / 2 - halfH);
  const tall = Math.min(across, down);
  const wide = Math.min(across, tall * 1.4);
  const fit = fitAmong(dots, wide, tall);
  return { wide, tall, base, fit };
}

/** For each dot, the long side at which its card, with the cards of its neighbours at the same size, just does not touch. */
export function fitAmong(dots: Dot[], wide: number, tall: number): number[] {
  const order = dots.map((_, index) => index).sort((a, b) => dots[a].hx - dots[b].hx);
  const out = new Array<number>(dots.length).fill(Infinity);
  const roots = dots.map((dot) => Math.sqrt(dot.ratio));
  const space = (a: number, b: number): number => {
    const [dx, dy] = [Math.abs(dots[a].hx - dots[b].hx) * wide, Math.abs(dots[a].hy - dots[b].hy) * tall];
    // Side by side the widths must fit in dx; one above the other the heights must fit in dy.
    return Math.max((2 * (dx - GAP)) / (roots[a] + roots[b]), (2 * (dy - GAP)) / (1 / roots[a] + 1 / roots[b]));
  };
  for (let at = 0; at < order.length; at++) {
    const i = order[at];
    let best = Infinity;
    for (let to = at - 1; to >= 0; to--) {
      if ((Math.abs(dots[i].hx - dots[order[to]].hx) * wide - GAP) / LONGEST >= best) break;
      best = Math.min(best, space(i, order[to]));
    }
    for (let to = at + 1; to < order.length; to++) {
      if ((Math.abs(dots[i].hx - dots[order[to]].hx) * wide - GAP) / LONGEST >= best) break;
      best = Math.min(best, space(i, order[to]));
    }
    out[i] = best;
  }
  return out;
}

export interface View {
  room: number;
  height: number;
  zoom: number;
  panX: number;
  panY: number;
}

/** The long side of dot `index`'s card in `view`, and where its middle is. */
export function cardOf(dots: Dot[], g: Geometry, index: number, view: View): { x: number; y: number; w: number; h: number } {
  const dot = dots[index];
  const side = Math.min(g.base * Math.pow(view.zoom, 0.8), 340, Math.max(LEAST, g.fit[index] * view.zoom));
  const root = Math.sqrt(dot.ratio);
  return {
    x: view.room / 2 + view.panX + dot.hx * g.wide * view.zoom,
    y: middleOf(view.height) + view.panY + dot.hy * g.tall * view.zoom,
    w: side * root,
    h: side / root,
  };
}

/** A card brought wholly inside the window, for the one that is looked at and so made larger than the others. */
export function inside(card: { x: number; y: number; w: number; h: number }, room: number, height: number): { x: number; y: number } {
  return {
    x: clamp(card.x, card.w / 2 + EDGE, Math.max(card.w / 2 + EDGE, room - card.w / 2 - EDGE)),
    y: clamp(card.y, card.h / 2 + TOP * 0.5, Math.max(card.h / 2 + TOP * 0.5, height - card.h / 2 - BOTTOM * 0.5)),
  };
}
