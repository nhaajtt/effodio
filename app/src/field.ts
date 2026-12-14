// The space the files stand in. Every file that was read is a picture here: the newest in front on the search page,
// each beside what it resembles on the map, and out of sight while there are results to look at. Between two places
// the pictures travel.

import * as api from "./api";
import { Kind } from "./api";
import { Instances } from "./instances";
import { clock, fileName } from "./ui";

export interface Point {
  file: number;
  x: number;
  y: number;
  kind: Kind;
  path: string;
  size: number;
  modified: number;
  info: Record<string, string | number>;
  /** How a piece of writing or a recording begins. */
  words?: string | null;
  /** Not read yet, so without a place on the map. */
  unplaced?: boolean;
}

/** Where a picture is on the screen: its middle, its sides, how deep it lies, how solid and how grey it is. */
type Spot = [x: number, y: number, w: number, h: number, z: number, alpha: number, grey: number];

export interface Tile extends Point {
  /** 0 is the newest. */
  order: number;
  hx: number;
  hy: number;
  ties: Tile[];
  ratio: number;
  from: Spot;
  now: Spot;
  chance: [number, number, number, number];
  layer: number;
  sharp: number;
  asked: boolean;
  /** When its picture arrived. */
  since: number;
}

export type Place = "home" | "map" | "away";

export interface Label {
  files: number[];
  element: HTMLElement;
}

const EYE = 1400;
const SMALL = 128;
const BIG = 640;
const BIGS = 14;
const STRIDE = 12;
/** The map is wider than it is high, as the window is. */
const WIDE = 1.5;

const VERTEX = `#version 300 es
precision highp float;
layout(location=0) in vec2 c;
layout(location=1) in vec4 box;
layout(location=2) in vec4 a;
layout(location=3) in vec4 b;
uniform vec2 uSize;
out vec2 vAt;
flat out vec4 vA, vB;
void main() {
  vec2 p = c * box.zw;
  float s = sin(b.z), k = cos(b.z);
  p = box.xy + vec2(p.x * k - p.y * s, p.x * s + p.y * k);
  gl_Position = vec4(p.x / uSize.x * 2. - 1., 1. - p.y / uSize.y * 2., 0., 1.);
  vAt = c + .5;
  vA = a;
  vB = b;
}`;

const FRAGMENT = `#version 300 es
precision highp float;
precision highp sampler2DArray;
in vec2 vAt;
flat in vec4 vA, vB;
uniform sampler2DArray uSmall, uBig;
uniform vec3 uGround, uBlank, uLine;
out vec4 o;
void main() {
  vec2 dx = dFdx(vAt), dy = dFdy(vAt);
  float texel = max(length(dx), length(dy));
  vec2 edge = min(vAt, 1. - vAt) / max(fwidth(vAt), vec2(1e-5));
  float solid = vA.z * clamp(min(edge.x, edge.y) + .5, 0., 1.);
  vec3 c = uBlank;
  if (vB.w < 0.) c = uLine;
  else {
    // Out of reach is out of focus.
    float soft = clamp((-vA.x - 420.) / 560., 0., 3.);
    if (vA.y >= 0.) {
      float lod = max(log2(texel * ${SMALL}.), 0.) + soft;
      vec3 s = textureLod(uSmall, vec3(vAt, vA.y), lod).rgb;
      if (soft > .05) {
        // One reading of a small picture shows its blocks; a ring of them doesn't.
        float r = .85 * exp2(lod) / ${SMALL}.;
        for (int i = 0; i < 8; i++) {
          float turn = float(i) * .7853982;
          s += textureLod(uSmall, vec3(vAt + r * vec2(cos(turn), sin(turn)) * (i % 2 == 0 ? 1. : .6), vA.y), lod).rgb;
        }
        s /= 9.;
      }
      c = mix(c, s, vB.y);
    }
    if (vB.x >= 0.) c = mix(c, textureLod(uBig, vec3(vAt, vB.x), max(log2(texel * ${BIG}.), 0.)).rgb, vB.y);
    c = mix(c, mix(vec3(dot(c, vec3(.3, .59, .11))), uGround, .66), vA.w);
    c = mix(c, uGround, clamp((-vA.x - 260.) / 2500., 0., 1.) * .9);
  }
  o = vec4(c * solid, solid);
}`;

const clamp = (x: number, low = 0, high = 1) => Math.min(high, Math.max(low, x));
const mix = (a: number, b: number, t: number) => a + (b - a) * t;
const smooth = (t: number) => t * t * (3 - 2 * t);
const settle = (t: number) => 1 - Math.pow(1 - t, 4);
const random = (seed: number) => {
  const x = Math.sin(seed * 127.1 + 311.7) * 43758.5453;
  return x - Math.floor(x);
};
const blend = (a: Spot, b: Spot, t: number): Spot => a.map((value, index) => mix(value, b[index], t)) as Spot;
const still = matchMedia("(prefers-reduced-motion: reduce)");

function middle(values: number[]): number {
  const sorted = [...values].sort((a, b) => a - b);
  return sorted[sorted.length >> 1] ?? 0;
}

/** A file's width by its height, as far as that's known before its picture is here. */
export function ratioOf(file: { kind: Kind; info: Record<string, string | number> }): number {
  const [w, h] = [Number(file.info.width), Number(file.info.height)];
  if (w && h) return clamp(w / h, 0.45, 2.4);
  return { image: 1.33, screenshot: 1.6, pdf: 0.77, doc: 0.86, audio: 1.5, video: 1.78 }[file.kind];
}

export class Field {
  readonly canvas = document.createElement("canvas");
  tiles: Tile[] = [];
  place: Place = "home";
  hidden = new Set<Kind>();
  labels: Label[] = [];
  focus: Tile | null = null;
  /** How much of the width the words at the left keep to themselves. */
  words = 0.415;
  /** The places of files that haven't been read yet. */
  private empty: Tile[] = [];
  /** The ties of files whose places on the map haven't been worked out yet. */
  private placed = 0;
  private unsettled: [number, number, number][] | null = null;
  onHover: (tile: Tile | null) => void = () => {};
  onPick: (tile: Tile | null) => void = () => {};
  /** The file in front on the search page, and where its picture is. */
  onFront: (tile: Tile | null) => void = () => {};

  /** The room at the right that something else covers. */
  private inset = 0;
  private hovered: Tile | null = null;
  /** How many files back in time the front one is, now and once the wheel has stopped. */
  private turn = 0;
  private turnTo = 0;
  private zoom = 1;
  private panX = 0;
  private panY = 0;
  private byFile = new Map<number, Tile>();
  private gl: WebGL2RenderingContext;
  private uniforms: Record<string, WebGLUniformLocation | null> = {};
  private instances = new Instances(STRIDE);
  private buffer: WebGLBuffer;
  private small: WebGLTexture;
  private big: WebGLTexture;
  private layers: number;
  private free: number[] = [];
  private bigs: (Tile | null)[] = Array(BIGS).fill(null);
  private bigAsked = new Set<Tile>();
  private queue: Tile[] = [];
  private keep = new Set<Tile>();
  private loading = 0;
  private width = 0;
  private height = 0;
  private time = 0;
  private began = 0;
  private frame = 0;
  private timer = 0;
  private front: Tile | null = null;
  private touched = performance.now();
  private pointer = { x: 0, y: 0 };
  private taken = new Set<number>();

  static make(): Field | null {
    try {
      return new Field();
    } catch {
      return null;
    }
  }

  private constructor() {
    const gl = this.canvas.getContext("webgl2", { antialias: false, alpha: false, powerPreference: "low-power" });
    if (!gl) throw new Error("no WebGL2");
    this.gl = gl;
    this.canvas.className = "field";
    this.canvas.setAttribute("aria-hidden", "true");
    const program = gl.createProgram()!;
    for (const [type, source] of [[gl.VERTEX_SHADER, VERTEX], [gl.FRAGMENT_SHADER, FRAGMENT]] as const) {
      const shader = gl.createShader(type)!;
      gl.shaderSource(shader, source);
      gl.compileShader(shader);
      if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) throw new Error(gl.getShaderInfoLog(shader) ?? "shader");
      gl.attachShader(program, shader);
    }
    gl.linkProgram(program);
    if (!gl.getProgramParameter(program, gl.LINK_STATUS)) throw new Error(gl.getProgramInfoLog(program) ?? "program");
    gl.useProgram(program);
    for (const name of ["uSize", "uSmall", "uBig", "uGround", "uBlank", "uLine"]) this.uniforms[name] = gl.getUniformLocation(program, name);
    gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-0.5, -0.5, 0.5, -0.5, -0.5, 0.5, 0.5, 0.5]), gl.STATIC_DRAW);
    gl.enableVertexAttribArray(0);
    gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);
    this.buffer = gl.createBuffer()!;
    gl.bindBuffer(gl.ARRAY_BUFFER, this.buffer);
    this.instances.onGrow = () => {
      gl.bindBuffer(gl.ARRAY_BUFFER, this.buffer);
      gl.bufferData(gl.ARRAY_BUFFER, this.instances.data.byteLength, gl.DYNAMIC_DRAW);
    };
    for (let index = 0; index < 3; index++) {
      gl.enableVertexAttribArray(index + 1);
      gl.vertexAttribPointer(index + 1, 4, gl.FLOAT, false, STRIDE * 4, index * 16);
      gl.vertexAttribDivisor(index + 1, 1);
    }
    gl.enable(gl.BLEND);
    gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
    this.layers = Math.min(gl.getParameter(gl.MAX_ARRAY_TEXTURE_LAYERS) as number, 768);
    this.small = this.stack(0, SMALL, this.layers);
    this.big = this.stack(1, BIG, BIGS);
    this.free = Array.from({ length: this.layers }, (_, index) => this.layers - 1 - index);
    gl.uniform1i(this.uniforms.uSmall, 0);
    gl.uniform1i(this.uniforms.uBig, 1);
    this.colours();
    this.listen();
    new ResizeObserver(() => this.measure()).observe(this.canvas);
  }

  private stack(unit: number, side: number, count: number): WebGLTexture {
    const gl = this.gl;
    const made = gl.createTexture()!;
    gl.activeTexture(gl.TEXTURE0 + unit);
    gl.bindTexture(gl.TEXTURE_2D_ARRAY, made);
    gl.texStorage3D(gl.TEXTURE_2D_ARRAY, Math.floor(Math.log2(side)) + 1, gl.RGBA8, side, side, count);
    gl.texParameteri(gl.TEXTURE_2D_ARRAY, gl.TEXTURE_MIN_FILTER, gl.LINEAR_MIPMAP_LINEAR);
    gl.texParameteri(gl.TEXTURE_2D_ARRAY, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D_ARRAY, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    return made;
  }

  /** Reads the page's colours again: the theme changed. */
  colours(): void {
    const style = getComputedStyle(document.documentElement);
    const read = (name: string, fallback: string) => {
      const value = parseInt((style.getPropertyValue(name).trim() || fallback).slice(1), 16);
      return [(value >> 16) / 255, ((value >> 8) & 255) / 255, (value & 255) / 255] as const;
    };
    const ground = read("--ground", "#e7eaed");
    this.gl.uniform3f(this.uniforms.uGround, ...ground);
    this.gl.uniform3f(this.uniforms.uBlank, ...read("--blank", "#d3d9de"));
    this.gl.uniform3f(this.uniforms.uLine, ...read("--blue", "#0b53f5"));
    this.gl.clearColor(...ground, 1);
    this.wake();
  }

  private measure(): void {
    const ratio = Math.min(2, window.devicePixelRatio || 1);
    this.width = this.canvas.clientWidth;
    this.height = this.canvas.clientHeight;
    this.canvas.width = Math.max(1, Math.round(this.width * ratio));
    this.canvas.height = Math.max(1, Math.round(this.height * ratio));
    this.gl.viewport(0, 0, this.canvas.width, this.canvas.height);
    this.gl.uniform2f(this.uniforms.uSize, this.width, this.height);
    this.ask();
    this.draw(performance.now());
    if (this.place === "home") this.onFront(this.front);
  }

  // ---- The files

  /** The files there are now. Ones already here stay where they are; new ones come in from the depth. */
  load(points: Point[], links: [number, number, number][]): void {
    const before = this.byFile;
    this.byFile = new Map();
    const arrived: Tile[] = [];
    this.tiles = points.map((point) => {
      const known = before.get(point.file);
      let tile: Tile;
      if (known && known.path === point.path) {
        before.delete(point.file);
        // Its words or its length are here now: its sheet is written again.
        if ((point.words && !known.words) || (point.info.duration && !known.info.duration)) this.drop(known);
        tile = Object.assign(known, { unplaced: false, words: null }, point, { ties: [] as Tile[] });
      } else {
        tile = {
          ...point,
          order: 0, hx: 0, hy: 0, ties: [], ratio: ratioOf(point), layer: -1, sharp: -1, asked: false, since: 0,
          from: [0, 0, 0, 0, 0, 0, 0], now: [0, 0, 0, 0, 0, 0, 0],
          chance: [random(point.file + 1), random(point.file + 401), random(point.file + 809), random(point.file + 1201)],
        };
        arrived.push(tile);
      }
      this.byFile.set(point.file, tile);
      return tile;
    });
    for (const gone of before.values()) this.drop(gone);
    for (const [a, b] of links) {
      const [first, second] = [this.byFile.get(a), this.byFile.get(b)];
      if (!first || !second) continue;
      first.ties.push(second);
      second.ties.push(first);
    }
    [...this.tiles].sort((a, b) => b.modified - a.modified || a.file - b.file).forEach((tile, order) => (tile.order = order));
    // Settling the map takes a moment: only when it's looked at.
    this.unsettled = links;
    this.placed = this.tiles.filter((tile) => !tile.unplaced).length;
    if (this.place === "map") this.settle();
    for (const tile of arrived) {
      const [x, y, w, h, z] = this.spot(tile);
      tile.now = [mix(x, this.width / 2, 0.15), mix(y, this.height / 2, 0.15), w * 0.45, h * 0.45, z - 900, 0, 0];
    }
    this.travel();
  }

  /** Empty sheets stand where files will be, as long as there are files still to read. */
  expect(more: boolean): void {
    const count = more ? Math.max(0, 64 - this.tiles.length) : 0;
    if (count === this.empty.length && this.empty[0]?.order === this.tiles.length) return;
    this.empty = Array.from({ length: count }, (_, index) => {
      const seed = this.tiles.length + index + 1;
      const point: Point = { file: -seed, x: 0, y: 0, kind: "image", path: "", size: 0, modified: 0, info: {} };
      const tile: Tile = {
        ...point,
        order: seed - 1, hx: 0, hy: 0, ties: [], ratio: [1.5, 0.75, 1.33, 1.5, 0.78, 1.78][seed % 6], layer: -1, sharp: -1, asked: true, since: 0,
        from: [0, 0, 0, 0, 0, 0, 0], now: [0, 0, 0, 0, 0, 0, 0],
        chance: [random(seed), random(seed + 401), random(seed + 809), random(seed + 1201)],
      };
      tile.now = this.spot(tile);
      tile.from = tile.now;
      return tile;
    });
    this.wake();
  }

  get(file: number): Tile | undefined {
    return this.byFile.get(file);
  }

  /** Places on the map: spread to fill the window, then settled so that no two files lie on each other and files
   *  that belong together draw near. (Not for very large libraries, where it's a cloud anyway.) */
  private settle(): void {
    if (!this.unsettled) return;
    this.spread(this.unsettled);
    this.unsettled = null;
  }

  private spread(links: [number, number, number][]): void {
    const tiles = this.tiles.filter((tile) => !tile.unplaced);
    if (!tiles.length) return;
    const along = (values: number[]) => {
      const sorted = [...values].sort((a, b) => a - b);
      const low = sorted[Math.floor(sorted.length * 0.01)];
      const high = sorted[Math.ceil(sorted.length * 0.99) - 1];
      return { middle: (low + high) / 2, half: Math.max((high - low) / 2, 1e-6) };
    };
    const [sx, sy] = [along(tiles.map((tile) => tile.x)), along(tiles.map((tile) => tile.y))];
    for (const tile of tiles) {
      tile.hx = ((tile.x - sx.middle) / sx.half) * WIDE;
      tile.hy = (tile.y - sy.middle) / sy.half;
    }
    if (tiles.length > 1400) return;
    const start = tiles.map((tile) => [tile.hx, tile.hy]);
    const apart = Math.min(0.42, Math.sqrt((4 * WIDE) / tiles.length) * 0.94);
    for (let round = 0; round < 90; round++) {
      const heat = 1 - round / 90;
      for (const [one, other, strength] of links) {
        const [a, b] = [this.byFile.get(one), this.byFile.get(other)];
        if (!a || !b) continue;
        const [dx, dy] = [b.hx - a.hx, b.hy - a.hy];
        const far = Math.hypot(dx, dy) || 1e-6;
        const pull = ((far - apart) / far) * 0.06 * strength * heat;
        a.hx += dx * pull;
        a.hy += dy * pull;
        b.hx -= dx * pull;
        b.hy -= dy * pull;
      }
      for (let i = 0; i < tiles.length; i++) {
        for (let j = i + 1; j < tiles.length; j++) {
          const [a, b] = [tiles[i], tiles[j]];
          let [dx, dy] = [b.hx - a.hx, b.hy - a.hy];
          const far = Math.hypot(dx, dy);
          if (far >= apart) continue;
          if (far < 1e-6) [dx, dy] = [Math.cos(i * 2.4), Math.sin(i * 2.4)];
          const push = ((apart - far) / (far || 1)) * 0.5;
          a.hx -= dx * push;
          a.hy -= dy * push;
          b.hx += dx * push;
          b.hy += dy * push;
        }
      }
      tiles.forEach((tile, index) => {
        tile.hx = clamp(tile.hx + (start[index][0] - tile.hx) * 0.02, -WIDE, WIDE);
        tile.hy = clamp(tile.hy + (start[index][1] - tile.hy) * 0.02, -1, 1);
      });
    }
  }

  // ---- The places

  arrange(place: Place, inset = 0): void {
    if (this.place === place && this.inset === inset) return;
    if (this.place !== place) {
      this.hovered = null;
      this.focus = null;
      this.canvas.style.cursor = "";
      if (place === "map") [this.zoom, this.panX, this.panY] = [1, 0, 0];
    }
    this.place = place;
    this.inset = inset;
    if (place === "map") this.settle();
    this.travel();
  }

  /** Sets off from where every picture is now to where it belongs. */
  private travel(): void {
    for (const tile of this.tiles) tile.from = [...tile.now];
    this.began = performance.now();
    this.ask();
    this.wake();
  }

  /** A small change (what's looked at): a short glide, not a journey. */
  nudge(): void {
    for (const tile of this.tiles) tile.from = [...tile.now];
    this.began = performance.now() - 420;
    this.wake();
  }

  /** Where a file's picture is on the screen, if it can be seen; it's then out of the field until `back`. */
  take(file: number): DOMRect | null {
    const tile = this.byFile.get(file);
    if (!tile) return null;
    const [x, y, w, h, , alpha] = tile.now;
    if (alpha < 0.05 || this.taken.has(file)) return null;
    this.taken.add(file);
    this.wake();
    const box = this.canvas.getBoundingClientRect();
    return new DOMRect(box.x + x - w / 2, box.y + y - h / 2, w, h);
  }

  /** Puts the files taken back, each starting from where it stood on the page. */
  back(places: Map<number, DOMRect>): void {
    this.taken.clear();
    const box = this.canvas.getBoundingClientRect();
    for (const [file, rect] of places) {
      const tile = this.byFile.get(file);
      if (tile) tile.now = [rect.x - box.x + rect.width / 2, rect.y - box.y + rect.height / 2, rect.width, rect.height, 0, 1, 0];
    }
  }

  /** How far each placed tile is from its nearest neighbour on the map at zoom 1 (it grows with the zoom), so that cards
   *  can be kept from lying on each other. Worked out again only when the size of the window or the tiles change. */
  private apart(tile: Tile): number {
    const { width: W, height: H } = this;
    const key = `${W}x${H}:${this.inset}:${this.tiles.length}`;
    if (this.apartKey !== key) {
      this.apartKey = key;
      this.apartBy.clear();
      const room = W - this.inset;
      const across = ((room - 70) * 0.47) / WIDE;
      const scale = Math.min(across, (H - 190) * 0.47);
      const wide = Math.min(across, scale * 1.4);
      const points = this.tiles.filter((one) => one.file >= 0 && !one.unplaced).map((one) => ({ one, x: one.hx * wide, y: one.hy * scale }));
      points.sort((a, b) => a.x - b.x);
      for (let i = 0; i < points.length; i++) {
        let best = Infinity;
        for (let j = i - 1; j >= 0 && points[i].x - points[j].x < best; j--) best = Math.min(best, Math.hypot(points[i].x - points[j].x, points[i].y - points[j].y));
        for (let j = i + 1; j < points.length && points[j].x - points[i].x < best; j++) best = Math.min(best, Math.hypot(points[i].x - points[j].x, points[i].y - points[j].y));
        this.apartBy.set(points[i].one, best);
      }
    }
    return this.apartBy.get(tile) ?? Infinity;
  }

  private apartKey = "";
  private apartBy = new Map<Tile, number>();

  private spot(tile: Tile): Spot {
    const { width: W, height: H } = this;
    const root = Math.sqrt(tile.ratio);
    const sides = (side: number): [number, number] => [side * root, side / root];
    const room = W - this.inset;
    if (this.place === "map") {
      if (tile.file < 0 || tile.unplaced) return [room / 2, H / 2, 0, 0, -1, 0, 0];
      const across = ((room - 70) * 0.47) / WIDE;
      const scale = Math.min(across, (H - 190) * 0.47) * this.zoom;
      // A wide window lets the map out sideways.
      const wide = Math.min(across * this.zoom, scale * 1.4);
      const base = clamp(Math.sqrt((room * H) / Math.max(1, this.placed)) * 0.6, 13, 96);
      const focus = this.hovered ?? this.focus;
      const near = !focus || tile === focus || focus.ties.includes(tile);
      // A card is no wider than the gap to its nearest neighbour (a little over, at most), so cards do not pile up.
      const cap = Math.max(14, 1.1 * this.apart(tile) * this.zoom);
      const [w, h] = sides(Math.min(base * Math.pow(this.zoom, 0.8), 340, cap) * (tile === focus ? 1.5 : 1));
      const depth = tile === focus ? 2 : near && focus ? 1 : 0;
      return [room / 2 + this.panX + tile.hx * wide, H / 2 + 22 + this.panY + tile.hy * scale, w, h, depth, this.hidden.has(tile.kind) ? 0 : 1, near ? 0 : 0.9];
    }
    const [a, b, , d] = tile.chance;
    // The words at the left keep their place.
    const left = Math.max(W * this.words, 396);
    const rank = tile.order - this.turn;
    const deep = (): Spot => {
      const z = -1150 - Math.min(Math.max(rank, 0), 360) * 7.4;
      const drift = Math.sin(this.time * 0.00011 + d * 6.3) * 9;
      const [w, h] = sides((330 * EYE) / (EYE - z));
      return [mix(left + w / 2, W * 1.02, a) + drift + this.pointer.x * z * 0.008, mix(0.08, 1, b) * H + drift * 0.6 + this.pointer.y * z * 0.006, w, h, z, rank > 420 ? 0 : 1, 0];
    };
    if (this.place === "away") {
      const [x, y, w, h] = deep();
      return [mix(W / 2, x, 0.7), mix(H / 2, y, 0.7), w * 0.4, h * 0.4, -3200, 0, 0];
    }
    const unit = Math.min((room * 0.54) / 800, (H - 110) / 770);
    const mx = Math.max(room * (this.inset ? 0.69 : 0.72), left + 400 * unit);
    const my = H * 0.5 + 10;
    const ring = (place: number): Spot => {
      const turn = ((place - 1) / 8) * Math.PI * 2 - Math.PI / 2 + 0.2;
      const [w, h] = sides(mix(172, 132, clamp((place - 1) / 7)) * unit);
      return [mx + Math.cos(turn) * 318 * unit, my + Math.sin(turn) * 286 * unit, w, h, -place * 8, 1, 0];
    };
    const first = (): Spot => [mx, my, ...sides(316 * unit), 60, 1, 0];
    if (rank < 0) {
      // Already passed: it goes by on the way back in time.
      const gone = smooth(clamp(-rank));
      const [x, y, w, h] = first();
      return [x - gone * room * 0.16, y + gone * H * 0.1, w * (1 + gone * 0.7), h * (1 + gone * 0.7), 60 + gone * 400, 1 - gone, 0];
    }
    if (rank < 1) return blend(first(), ring(1), smooth(rank));
    if (rank <= 8) return ring(rank);
    return rank < 10 ? blend(ring(8), deep(), smooth((rank - 8) / 2)) : deep();
  }

  // ---- Drawing

  wake(): void {
    if (this.frame) return;
    this.frame = requestAnimationFrame((now) => {
      this.frame = 0;
      this.draw(now);
    });
  }

  private draw(now: number): void {
    const gl = this.gl;
    if (!this.width || !this.height) return;
    this.time = now;
    const turning = Math.abs(this.turnTo - this.turn) > 0.002;
    this.turn = turning && !still.matches ? mix(this.turn, this.turnTo, 0.14) : this.turnTo;
    const age = still.matches ? 9 : (now - this.began) / 1000;
    for (const tile of [...this.tiles, ...this.empty]) {
      const target = this.spot(tile);
      const t = clamp((age - tile.chance[0] * 0.28) / 0.95);
      tile.now = t >= 1 ? target : blend(tile.from, target, settle(t));
    }
    const order = [...this.tiles, ...this.empty].sort((a, b) => a.now[4] - b.now[4]);
    this.instances.reset();
    const put = (spot: Spot, layer: number, sharp: number, shown: number, turn: number, kind: number) => {
      const [x, y, w, h, z, alpha, grey] = spot;
      this.instances.put([x, y, w, h, z, layer, alpha, grey, sharp, shown, turn, kind]);
    };
    const focus = this.place === "map" ? (this.hovered ?? this.focus) : null;
    let lines = !focus;
    let fresh = false;
    for (const tile of order) {
      // The ties of the one that's looked at lie over the others and under the files they join.
      if (!lines && tile.now[4] > 0.5) {
        lines = true;
        for (const other of focus!.ties.slice(0, 24)) {
          if (this.hidden.has(other.kind)) continue;
          const [dx, dy] = [other.now[0] - focus!.now[0], other.now[1] - focus!.now[1]];
          put([focus!.now[0] + dx / 2, focus!.now[1] + dy / 2, Math.hypot(dx, dy), 2.5, 0, 1, 0], -1, -1, 0, Math.atan2(dy, dx), -1);
        }
      }
      const [x, y, w, h, , alpha] = tile.now;
      if (alpha < 0.004 || this.taken.has(tile.file) || x + w < 0 || y + h < 0 || x - w > this.width || y - h > this.height) continue;
      const shown = tile.since ? clamp((now - tile.since) / 420) : 0;
      if (tile.since && shown < 1) fresh = true;
      put(tile.now, tile.layer, tile.sharp, shown, 0, 0);
    }
    gl.clear(gl.COLOR_BUFFER_BIT);
    const count = this.instances.rows;
    if (count) {
      gl.bindBuffer(gl.ARRAY_BUFFER, this.buffer);
      gl.bufferSubData(gl.ARRAY_BUFFER, 0, this.instances.data, 0, count * STRIDE);
      gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 4, count);
    }
    if (this.place === "map") this.name(clamp(age / 1.2));
    if (this.place === "home") {
      const front = order.find((tile) => tile.order === Math.round(this.turn)) ?? null;
      if (front !== this.front || age < 1.4 || turning) {
        this.front = front;
        this.onFront(front);
      }
      if (turning) this.askSoon();
    }
    // The drifting stops when nobody has been here for a while, or the window isn't the one in use.
    const idle = this.place === "home" && !still.matches && document.hasFocus() && now - this.touched < 25_000;
    if (age < 1.4 || turning || fresh || idle) this.wake();
  }

  /** Puts the map's names above what they name, where there's room. */
  private name(shown: number): void {
    const taken: [number, number, number, number][] = [];
    const quiet = !!(this.hovered ?? this.focus);
    // Where the cards are now: a name never lies on one.
    const cards: [number, number, number, number][] = [];
    for (const tile of this.tiles) {
      if (tile.file < 0 || tile.unplaced || this.hidden.has(tile.kind)) continue;
      const [x, y, w, h] = this.spot(tile);
      cards.push([x - w / 2, y - h / 2, w, h]);
    }
    const onCard = (x: number, y: number, w: number, h: number) => cards.some(([a, b, c, d]) => x < a + c + 4 && x + w + 4 > a && y < b + d + 4 && y + h + 4 > b);
    for (const { files, element } of this.labels) {
      const members = files.map((file) => this.byFile.get(file)).filter((tile): tile is Tile => !!tile && !this.hidden.has(tile.kind));
      const [w, h] = [element.offsetWidth || 90, element.offsetHeight || 30];
      const x = middle(members.map((tile) => tile.now[0])) - w / 2;
      // Above the top edge of what it names, so that it never lies on a card.
      let y = Math.min(...members.map((tile) => { const [, top, , tall] = this.spot(tile); return top - tall / 2; }), Infinity) - h - 10;
      // Above something else's cards? Then higher, a few times, and if there is no free place the name stays away.
      for (let tries = 0; tries < 5 && Number.isFinite(y) && onCard(x, y, w, h); tries++) y -= h + 8;
      const clear = members.length > 2 && !onCard(x, y, w, h) && x > 12 && y > 130 && x + w < this.width - this.inset - 12 && y + h < this.height - 64
        && !taken.some(([a, b, c, d]) => x < a + c + 14 && x + w + 14 > a && y < b + d + 12 && y + h + 12 > b);
      element.style.opacity = clear && !quiet ? String(shown) : "0";
      element.style.transform = `translate(${Math.round(x)}px, ${Math.round(y)}px)`;
      if (clear) taken.push([x, y, w, h]);
    }
  }

  // ---- The pictures

  private askSoon(): void {
    clearTimeout(this.timer);
    this.timer = window.setTimeout(() => this.ask(), 120);
  }

  /** Decides which pictures are needed for what's in view, the most looked-at first. */
  private ask(): void {
    if (!this.width || this.place === "away") return;
    const spots = new Map(this.tiles.map((tile) => [tile, this.spot(tile)]));
    const seen = (tile: Tile) => {
      const [x, y, w, h] = spots.get(tile)!;
      return x + w > 0 && y + h > 0 && x - w < this.width && y - h < this.height;
    };
    const wanted = [...this.tiles]
      .sort((a, b) => a.order - b.order)
      .filter((tile) => (this.place === "map" ? seen(tile) : tile.order >= this.turnTo - 2))
      .slice(0, this.place === "map" ? this.layers : 420);
    this.keep = new Set(wanted);
    this.queue = wanted.filter((tile) => tile.layer < 0 && !tile.asked);
    // The few that are large on the screen get a larger picture.
    const large = wanted.filter((tile) => Math.max(spots.get(tile)![2], spots.get(tile)![3]) > 112).slice(0, BIGS - 2);
    for (const tile of large) if (tile.sharp < 0 && !this.bigAsked.has(tile)) void this.sharpen(tile, large);
    this.pump();
  }

  private pump(): void {
    while (this.loading < 5 && this.queue.length) {
      const tile = this.queue.shift()!;
      if (tile.asked || tile.layer >= 0 || !this.byFile.has(tile.file)) continue;
      tile.asked = true;
      this.loading++;
      this.picture(tile, SMALL)
        .then((image) => {
          if (this.byFile.get(tile.file) !== tile) return;
          if (!this.free.length) {
            const other = this.tiles.find((one) => one.layer >= 0 && !this.keep.has(one));
            if (!other) return;
            this.drop(other);
          }
          tile.layer = this.free.pop()!;
          this.upload(0, this.small, tile.layer, SMALL, image);
          tile.since ||= performance.now();
          this.wake();
        }, () => {})
        .finally(() => {
          tile.asked = false;
          this.loading--;
          this.pump();
        });
    }
  }

  private drop(tile: Tile): void {
    if (tile.layer >= 0) this.free.push(tile.layer);
    if (tile.sharp >= 0) this.bigs[tile.sharp] = null;
    tile.layer = tile.sharp = -1;
    tile.since = 0;
  }

  private async sharpen(tile: Tile, large: Tile[]): Promise<void> {
    this.bigAsked.add(tile);
    try {
      const image = await this.picture(tile, BIG);
      let slot = this.bigs.indexOf(null);
      if (slot < 0) slot = this.bigs.findIndex((other) => other && !large.includes(other));
      if (slot < 0 || this.byFile.get(tile.file) !== tile) return;
      const before = this.bigs[slot];
      if (before) before.sharp = -1;
      this.bigs[slot] = tile;
      this.upload(1, this.big, slot, BIG, image);
      tile.sharp = slot;
      tile.since ||= performance.now();
      this.wake();
    } catch {
      /* the small one stays */
    } finally {
      this.bigAsked.delete(tile);
    }
  }

  private upload(unit: number, texture: WebGLTexture, layer: number, side: number, image: CanvasImageSource): void {
    const gl = this.gl;
    gl.activeTexture(gl.TEXTURE0 + unit);
    gl.bindTexture(gl.TEXTURE_2D_ARRAY, texture);
    let from = image;
    for (let level = 0, size = side; size >= 1; level++, size >>= 1) {
      const next = document.createElement("canvas");
      next.width = next.height = size;
      const pen = next.getContext("2d")!;
      pen.imageSmoothingQuality = "high";
      pen.fillStyle = "#fff";
      pen.fillRect(0, 0, size, size);
      pen.drawImage(from, 0, 0, size, size);
      gl.texSubImage3D(gl.TEXTURE_2D_ARRAY, level, 0, 0, layer, size, size, 1, gl.RGBA, gl.UNSIGNED_BYTE, next);
      from = next;
    }
  }

  private async picture(tile: Tile, side: number): Promise<CanvasImageSource> {
    if (tile.kind === "doc" || tile.kind === "audio") return sheet(tile, tile.ratio, side);
    try {
      const url = tile.kind === "pdf"
        ? api.cacheUrl((await api.pageImage(tile.path, 1, side === SMALL ? 320 : 900)).path)
        : await api.thumbnail(tile.path, side === SMALL ? 256 : 768);
      const image = new Image();
      image.crossOrigin = "anonymous";
      image.src = url;
      await image.decode();
      tile.ratio = clamp(image.naturalWidth / image.naturalHeight, 0.45, 2.4);
      return image;
    } catch {
      return sheet(tile, tile.ratio, side);
    }
  }

  // ---- The pointer

  /** The topmost file at a point of the window. */
  private at(x: number, y: number): Tile | null {
    let best: Tile | null = null;
    for (const tile of this.tiles) {
      const [cx, cy, w, h, z, alpha] = tile.now;
      if (alpha < 0.5 || this.taken.has(tile.file) || z < -1900) continue;
      if (Math.abs(x - cx) > w / 2 + 1 || Math.abs(y - cy) > h / 2 + 1) continue;
      if (!best || z >= best.now[4]) best = tile;
    }
    return best;
  }

  private hover(tile: Tile | null): void {
    if (tile === this.hovered) return;
    this.hovered = tile;
    this.canvas.style.cursor = tile ? "pointer" : "";
    this.onHover(tile);
    if (this.place === "map") this.nudge();
  }

  private listen(): void {
    const canvas = this.canvas;
    let held: { x: number; y: number; moved: boolean } | null = null;
    const here = (event: MouseEvent) => {
      const box = canvas.getBoundingClientRect();
      return [event.clientX - box.left, event.clientY - box.top] as const;
    };
    window.addEventListener("pointermove", (event) => {
      this.touched = performance.now();
      this.pointer = { x: event.clientX / innerWidth - 0.5, y: event.clientY / innerHeight - 0.5 };
      if (this.place === "home") this.wake();
    });
    window.addEventListener("focus", () => {
      this.touched = performance.now();
      this.wake();
    });
    canvas.addEventListener("pointerdown", (event) => {
      held = { x: event.clientX, y: event.clientY, moved: false };
      canvas.setPointerCapture(event.pointerId);
    });
    canvas.addEventListener("pointermove", (event) => {
      if (!held || this.place !== "map") return this.hover(this.at(...here(event)));
      const [dx, dy] = [event.clientX - held.x, event.clientY - held.y];
      if (!held.moved && Math.hypot(dx, dy) < 4) return;
      held = { x: event.clientX, y: event.clientY, moved: true };
      this.panX += dx;
      this.panY += dy;
      this.hover(null);
      this.began = 0;
      this.wake();
    });
    canvas.addEventListener("pointerup", (event) => {
      const moved = held?.moved;
      held = null;
      if (moved) this.ask();
      else this.onPick(this.at(...here(event)));
    });
    canvas.addEventListener("pointerleave", () => this.hover(null));
    canvas.addEventListener("wheel", (event) => {
      event.preventDefault();
      if (this.place === "home") this.roll(Math.sign(event.deltaY) * Math.max(1, Math.round(Math.abs(event.deltaY) / 120)));
      if (this.place !== "map") return;
      const [x, y] = here(event);
      const next = clamp(this.zoom * Math.exp(-event.deltaY * 0.0015), 0.7, 40);
      const [px, py] = [x - (this.width - this.inset) / 2, y - this.height / 2 - 22];
      this.panX = px - ((px - this.panX) * next) / this.zoom;
      this.panY = py - ((py - this.panY) * next) / this.zoom;
      this.zoom = next;
      this.began = 0;
      this.askSoon();
      this.wake();
    }, { passive: false });
  }

  /** Further back in time by `steps` files, or forward again. */
  roll(steps: number): void {
    this.turnTo = clamp(Math.round(this.turnTo) + steps, 0, Math.max(0, this.tiles.length - 1));
    this.touched = performance.now();
    this.wake();
  }
}

/** Writing and sound have no picture of their own: a sheet with the file's name, and how long it lasts. */
function sheet(file: Point, ratio: number, side: number): HTMLCanvasElement {
  const canvas = document.createElement("canvas");
  const sound = file.kind === "audio" || file.kind === "video";
  canvas.width = Math.round(side * Math.min(1, ratio));
  canvas.height = Math.round(side * Math.min(1, 1 / ratio));
  const pen = canvas.getContext("2d")!;
  const unit = Math.min(canvas.width, canvas.height) / 100;
  pen.fillStyle = sound ? "#0b0e13" : "#ffffff";
  pen.fillRect(0, 0, canvas.width, canvas.height);
  pen.fillStyle = sound ? "#ffffff" : "#0b0e13";
  pen.textBaseline = "top";
  const pad = 9 * unit;
  let y = pad;
  if (sound && file.info.duration) {
    pen.font = `560 ${34 * unit}px Geologica, sans-serif`;
    pen.fillText(clock(Number(file.info.duration)), pad, y);
    y += 42 * unit;
  }
  pen.font = `560 ${(sound ? 11 : 14) * unit}px Geologica, sans-serif`;
  const write = (text: string, height: number) => {
    let line = "";
    for (const word of text.split(/(?<=[\s_-])/)) {
      if (line && pen.measureText(line + word).width > canvas.width - pad * 2) {
        pen.fillText(line, pad, y);
        y += height * unit;
        line = "";
      }
      line += word;
    }
    pen.fillText(line, pad, y);
    y += height * unit;
  };
  write(sound ? fileName(file.path) : fileName(file.path).replace(/\.\w+$/, ""), sound ? 14 : 16);
  if (file.words) {
    y += 3 * unit;
    pen.font = `400 ${7.4 * unit}px Geologica, sans-serif`;
    write(file.words.replace(/^#.*?\n|[#*_`>]+ ?/g, "").replace(/\s+/g, " "), 10.6);
  }
  return canvas;
}
