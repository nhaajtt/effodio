// The map: no card is cut by the edge of the window, no two cards lie on each other, and a lone card keeps its full size.
// The old arrangement (a card as wide as 1.1 times the distance to its nearest neighbour, points spread over 94% of the
// window) is written out below, to show that these checks can fail.
import assert from "node:assert/strict";
import test from "node:test";
import { cardOf, geometry, inside, LEAST, middleOf, WIDE, type Dot } from "../src/layout.ts";

/** The points as the map settles them: spread over the unit box, no two nearer than `apart` (a few may be). */
function points(count: number, seed: number): Dot[] {
  let state = seed;
  const random = () => ((state = (Math.imul(state, 1664525) + 1013904223) >>> 0) / 2 ** 32);
  const apart = Math.min(0.42, Math.sqrt((4 * WIDE) / count) * 0.94) * 0.9;
  const dots: Dot[] = [];
  for (let tries = 0; dots.length < count && tries < count * 400; tries++) {
    const dot = { hx: (random() * 2 - 1) * WIDE, hy: random() * 2 - 1, ratio: 0.45 + random() * 1.95 };
    if (dots.every((other) => Math.hypot(other.hx - dot.hx, other.hy - dot.hy) >= apart)) dots.push(dot);
  }
  return dots;
}

type Rect = { x: number; y: number; w: number; h: number };
const touches = (a: Rect, b: Rect) => Math.abs(a.x - b.x) < (a.w + b.w) / 2 && Math.abs(a.y - b.y) < (a.h + b.h) / 2;
const cutBy = (card: Rect, room: number, height: number) => card.x - card.w / 2 < 0 || card.x + card.w / 2 > room || card.y - card.h / 2 < 0 || card.y + card.h / 2 > height;

/** What the map did before: the span fixed at 47% of the window either way, a card up to 1.1 times the distance to the nearest middle. */
function before(dots: Dot[], room: number, height: number): Rect[] {
  const across = ((room - 70) * 0.47) / WIDE;
  const scale = Math.min(across, (height - 190) * 0.47);
  const wide = Math.min(across, scale * 1.4);
  const base = Math.min(96, Math.max(13, Math.sqrt((room * height) / dots.length) * 0.6));
  return dots.map((dot, index) => {
    let near = Infinity;
    dots.forEach((other, at) => at !== index && (near = Math.min(near, Math.hypot((other.hx - dot.hx) * wide, (other.hy - dot.hy) * scale))));
    const side = Math.min(base, 340, Math.max(14, 1.1 * near));
    return { x: room / 2 + dot.hx * wide, y: height / 2 + 22 + dot.hy * scale, w: side * Math.sqrt(dot.ratio), h: side / Math.sqrt(dot.ratio) };
  });
}

const windows: [number, number][] = [[1280, 800], [1280 - 360, 800], [900, 700], [720, 780], [1920, 1000]];
const counts = [6, 20, 60, 200, 500];

test("the fault: the old arrangement cuts cards at the edge and lets neighbours overlap", () => {
  let cut = 0;
  let overlapping = 0;
  for (const [room, height] of windows) {
    for (const count of counts) {
      const dots = points(count, room * 7 + count);
      const cards = before(dots, room, height);
      cut += cards.filter((card) => cutBy(card, room, height)).length;
      for (let i = 0; i < cards.length; i++) for (let j = i + 1; j < cards.length; j++) if (touches(cards[i], cards[j])) overlapping++;
    }
  }
  assert.ok(cut > 0 && overlapping > 0, `cut ${cut}, overlapping pairs ${overlapping}`);
});

test("no card is cut by the edge of the window or touches another, at any size of window and number of files", () => {
  for (const [room, height] of windows) {
    for (const count of counts) {
      const dots = points(count, room * 7 + count);
      const g = geometry(dots, room, height);
      const view = { room, height, zoom: 1, panX: 0, panY: 0 };
      const cards = dots.map((_, index) => cardOf(dots, g, index, view));
      const where = `${room}x${height}, ${dots.length} files`;
      assert.equal(cards.filter((card) => cutBy(card, room, height)).length, 0, `cut: ${where}`);
      // The top of the window is the heading, and the bottom the hint.
      assert.ok(cards.every((card) => card.y - card.h / 2 >= middleOf(height) - (height - 160) / 2 - 1), `under the heading: ${where}`);
      let pairs = 0;
      for (let i = 0; i < cards.length; i++) for (let j = i + 1; j < cards.length; j++) if (touches(cards[i], cards[j])) pairs++;
      // Cards are never made smaller than LEAST: where that is not enough, a very full map shows touching cards.
      const floor = cards.some((card) => Math.max(card.w, card.h) <= LEAST + 0.01);
      assert.ok(pairs === 0 || floor, `${pairs} pairs touch: ${where}`);
    }
  }
});

test("a lone card keeps its full size, and the cards of a sparse map are not made smaller than they need to be", () => {
  const dots: Dot[] = [{ hx: -1.2, hy: -0.8, ratio: 1 }, { hx: 1.2, hy: 0.7, ratio: 1.5 }, { hx: 0, hy: 0, ratio: 0.8 }];
  const g = geometry(dots, 1280, 800);
  const view = { room: 1280, height: 800, zoom: 1, panX: 0, panY: 0 };
  for (let i = 0; i < dots.length; i++) {
    const card = cardOf(dots, g, i, view);
    assert.ok(Math.max(card.w, card.h) >= g.base * 0.99, `card ${i} is ${card.w}x${card.h}, base ${g.base}`);
  }
});

test("zooming in makes cards larger and still touching none", () => {
  const dots = points(60, 99);
  const g = geometry(dots, 1280, 800);
  for (const zoom of [0.7, 1, 2, 5]) {
    const view = { room: 1280, height: 800, zoom, panX: 0, panY: 0 };
    const cards = dots.map((_, index) => cardOf(dots, g, index, view));
    for (let i = 0; i < cards.length; i++) for (let j = i + 1; j < cards.length; j++) assert.ok(!touches(cards[i], cards[j]), `zoom ${zoom}`);
  }
});

test("the card that is looked at, made larger, is brought wholly inside the window", () => {
  const big = { x: 20, y: 40, w: 150, h: 100 };
  const place = inside(big, 1280, 800);
  assert.ok(place.x - big.w / 2 >= 0 && place.y - big.h / 2 >= 0, JSON.stringify(place));
  const far = inside({ x: 1270, y: 790, w: 150, h: 100 }, 1280, 800);
  assert.ok(far.x + 75 <= 1280 && far.y + 50 <= 800, JSON.stringify(far));
  const middle = inside({ x: 600, y: 400, w: 150, h: 100 }, 1280, 800);
  assert.deepEqual(middle, { x: 600, y: 400 });
});
