// The files behind the page: 240 of them in one space, and the frames of one film. Every section asks them to stand
// somewhere else, and between two sections they travel.
export const still = matchMedia("(prefers-reduced-motion: reduce)");

const FILES = 240, FRAMES = 60, ALL = FILES + FRAMES, EYE = 1400, PARTS = 11;
const COLS = 16;

const VERTEX = `#version 300 es
precision highp float;
layout(location=0) in vec2 c;
layout(location=1) in vec4 p;
layout(location=2) in vec4 r;
layout(location=3) in vec4 u;
uniform vec2 uSize;
out vec2 vAt;
out float vFar;
flat out vec4 vOne;
void main() {
  vec3 at = p.xyz + r.xyz * c.x + u.xyz * c.y;
  float w = (${EYE}. - at.z) / ${EYE}.;
  vec2 mid = uSize * .5, s = at.xy - mid;
  gl_Position = vec4(s.x / mid.x, -s.y / mid.y, 0., w);
  if (w < .05) gl_Position = vec4(2., 2., 2., 1.);
  vAt = c + .5;
  vFar = at.z;
  vec3 n = cross(r.xyz, u.xyz);
  vOne = vec4(p.w, r.w, u.w, abs(n.z) / max(1., length(n)));
}`;

const FRAGMENT = `#version 300 es
precision highp float;
precision highp sampler2DArray;
in vec2 vAt;
in float vFar;
flat in vec4 vOne;
uniform sampler2DArray uFiles, uFilm;
uniform sampler2D uSharp;
uniform vec3 uAbove, uBelow;
uniform float uEdge, uBlur, uNear;
out vec4 o;
void main() {
  vec3 ground = gl_FragCoord.y > uEdge ? uAbove : uBelow;
  // Out of reach is out of focus.
  float far = clamp((-vFar - 260.) / 2300., 0., 1.);
  float soft = uBlur * clamp((-vFar - 420.) / 520., 0., 3.2);
  vec3 c = vOne.x < ${FILES}. ? texture(uFiles, vec3(vAt, vOne.x), soft).rgb : texture(uFilm, vec3(vAt, vOne.x - ${FILES}.)).rgb;
  if (vOne.x == uNear) c = texture(uSharp, vAt).rgb;
  float grey = dot(c, vec3(.3, .59, .11));
  c = mix(c, mix(vec3(grey), ground, .62), vOne.z);
  c *= .58 + .42 * vOne.w;
  c = mix(c, ground, far * .86);
  vec2 edge = min(vAt, 1. - vAt) / max(fwidth(vAt), vec2(1e-5));
  float line = min(edge.x, edge.y);
  c = mix(c, vec3(.5), .16 * (1. - clamp(line - 1., 0., 1.)) * (1. - far));
  float a = vOne.y * clamp(line + .5, 0., 1.);
  o = vec4(c * a, a);
}`;

const random = (seed) => { const x = Math.sin(seed * 127.1 + 311.7) * 43758.5453; return x - Math.floor(x); };
const mix = (a, b, t) => a + (b - a) * t;
const clamp = (x, a = 0, b = 1) => Math.min(b, Math.max(a, x));
const smooth = (t) => t * t * (3 - 2 * t);

// The strokes of the name, in units of the height of a small letter.
const STROKES = [
  [[0, -0.42], [0, 1]], [[0.1, -0.42], [0.74, -0.42]], [[0.1, 0.29], [0.64, 0.29]], [[0.1, 1], [0.74, 1]],
  [[1.62, -0.44], [1.46, -0.42], [1.34, -0.24], [1.34, 1]], [[1.06, 0.14], [1.64, 0.14]],
  [[2.36, -0.44], [2.2, -0.42], [2.08, -0.24], [2.08, 1]], [[1.8, 0.14], [2.38, 0.14]],
  "o2.98", "o4.16", [[4.6, -0.5], [4.6, 1]], [[5.02, 0.14], [5.02, 1]], [[5.02, -0.4], [5.02, -0.3]], "o5.82",
];
const NAME = [-0.14, -0.62, 6.42, 1.76];
function letters() {
  const strokes = STROKES.map((s) => {
    if (typeof s !== "string") return { points: s, round: false };
    const x = +s.slice(1), points = [];
    for (let i = 0; i <= 48; i++) { const a = (i / 48) * Math.PI * 2; points.push([x + Math.sin(a) * 0.44, 0.57 - Math.cos(a) * 0.44]); }
    return { points, round: true };
  }).map((s) => {
    let length = 0;
    const steps = s.points.slice(1).map((p, i) => { const d = Math.hypot(p[0] - s.points[i][0], p[1] - s.points[i][1]); length += d; return d; });
    return { ...s, steps, length };
  });
  const all = strokes.reduce((a, s) => a + s.length + 0.1, 0), places = [];
  strokes.forEach((s, k) => {
    const n = Math.max(2, Math.round(((s.length + 0.1) / all) * FILES));
    for (let i = 0; i < n && places.length < FILES; i++) places.push([k, i / (s.round ? n : n - 1)]);
  });
  while (places.length < FILES) places.push([places.length % strokes.length, random(places.length)]);
  return (i, shift) => {
    const [k, t] = places[i], s = strokes[k];
    let at = (s.round ? (t + shift) % 1 : t) * s.length, n = 0;
    while (n < s.steps.length - 1 && at > s.steps[n]) at -= s.steps[n++];
    const a = s.points[n], b = s.points[n + 1], u = clamp(at / s.steps[n]);
    return [mix(a[0], b[0], u), mix(a[1], b[1], u)];
  };
}

export function field({ data, told, drawn }) {
  const canvas = document.createElement("canvas");
  canvas.className = "field-of-files";
  canvas.setAttribute("aria-hidden", "true");
  const gl = canvas.getContext("webgl2", { antialias: false, alpha: false, powerPreference: "high-performance" });
  if (!gl) return null;
  const program = gl.createProgram();
  for (const [type, source] of [[gl.VERTEX_SHADER, VERTEX], [gl.FRAGMENT_SHADER, FRAGMENT]]) {
    const shader = gl.createShader(type);
    gl.shaderSource(shader, source);
    gl.compileShader(shader);
    if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) { console.error(gl.getShaderInfoLog(shader)); return null; }
    gl.attachShader(program, shader);
  }
  gl.linkProgram(program);
  if (!gl.getProgramParameter(program, gl.LINK_STATUS)) { console.error(gl.getProgramInfoLog(program)); return null; }
  gl.useProgram(program);
  document.body.prepend(canvas);
  document.documentElement.classList.add("live");
  const u = new Proxy({}, { get: (seen, name) => (name in seen ? seen[name] : (seen[name] = gl.getUniformLocation(program, name))) });

  gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
  gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-0.5, -0.5, 0.5, -0.5, -0.5, 0.5, 0.5, 0.5]), gl.STATIC_DRAW);
  gl.enableVertexAttribArray(0);
  gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);
  const live = new Float32Array(ALL * 12);
  gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
  gl.bufferData(gl.ARRAY_BUFFER, live.byteLength, gl.DYNAMIC_DRAW);
  for (let i = 0; i < 3; i++) {
    gl.enableVertexAttribArray(i + 1);
    gl.vertexAttribPointer(i + 1, 4, gl.FLOAT, false, 48, i * 16);
    gl.vertexAttribDivisor(i + 1, 1);
  }
  gl.enable(gl.BLEND);
  gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);

  // Pictures. A small sheet is here at once; the sharp one takes its place when it arrives.
  const small = Math.min(innerWidth, innerHeight) < 600;
  const stack = (unit, w, h, count) => {
    const made = gl.createTexture();
    gl.activeTexture(gl.TEXTURE0 + unit);
    gl.bindTexture(gl.TEXTURE_2D_ARRAY, made);
    gl.texStorage3D(gl.TEXTURE_2D_ARRAY, Math.floor(Math.log2(Math.max(w, h))) + 1, gl.RGBA8, w, h, count);
    gl.texParameteri(gl.TEXTURE_2D_ARRAY, gl.TEXTURE_MIN_FILTER, gl.LINEAR_MIPMAP_LINEAR);
    gl.texParameteri(gl.TEXTURE_2D_ARRAY, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D_ARRAY, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    const cut = document.createElement("canvas");
    cut.width = w; cut.height = h;
    const ctx = cut.getContext("2d", { willReadFrequently: false });
    return async (url, cols, rows, pause) => {
      const image = new Image();
      image.src = url;
      await image.decode();
      const sw = image.naturalWidth / cols, sh = image.naturalHeight / rows;
      for (let i = 0; i < count; i++) {
        ctx.drawImage(image, (i % cols) * sw, Math.floor(i / cols) * sh, sw, sh, 0, 0, w, h);
        gl.activeTexture(gl.TEXTURE0 + unit);
        gl.texSubImage3D(gl.TEXTURE_2D_ARRAY, 0, 0, 0, i, w, h, 1, gl.RGBA, gl.UNSIGNED_BYTE, cut);
        if (pause && i % 16 === 15) await new Promise(requestAnimationFrame);
      }
      gl.activeTexture(gl.TEXTURE0 + unit);
      gl.generateMipmap(gl.TEXTURE_2D_ARRAY);
    };
  };
  const side = small ? 128 : 256;
  const files = stack(0, side, side, FILES), film = stack(1, small ? 240 : 480, small ? 135 : 270, FRAMES);
  gl.uniform1i(u.uFiles, 0);
  gl.uniform1i(u.uFilm, 1);
  gl.uniform1i(u.uSharp, 2);
  gl.uniform1f(u.uNear, -1);
  const sharp = gl.createTexture();
  // The one in front is looked at closely, so it gets its own, larger picture.
  let wanted = -1;
  const sharpen = async (i) => {
    if (i === wanted) return;
    wanted = i;
    gl.uniform1f(u.uNear, -1);
    if (i < 0) return;
    const image = new Image();
    image.src = `pictures/files/${i}.webp`;
    try { await image.decode(); } catch { return; }
    if (wanted !== i) return;
    gl.activeTexture(gl.TEXTURE2);
    gl.bindTexture(gl.TEXTURE_2D, sharp);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, image);
    gl.generateMipmap(gl.TEXTURE_2D);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR_MIPMAP_LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    gl.uniform1f(u.uNear, i);
    if (still.matches) draw(0);
  };
  let shown = 0, filmAsked = false;
  files("pictures/sheet-small.webp", COLS, FILES / COLS).then(() => { shown = 1; draw(0); return files("pictures/sheet.webp", COLS, FILES / COLS, true); }).then(() => draw(0), () => {});

  let width = 0, height = 0, ratio = 1, time = 0;
  const size = () => {
    width = document.documentElement.clientWidth; height = innerHeight; ratio = Math.min(2, devicePixelRatio || 1);
    canvas.width = Math.round(width * ratio); canvas.height = Math.round(height * ratio);
    gl.viewport(0, 0, canvas.width, canvas.height);
    gl.uniform2f(u.uSize, width, height);
  };
  size();

  const name = letters();
  const chance = Array.from({ length: ALL }, (_, i) => [random(i + 1), random(i + 401), random(i + 809), random(i + 1201)]);
  const state = { asked: null, steps: [], step: 0, picked: null, over: -1, warranty: data.ids.indexOf("warranty"), head: 0 };
  const pointer = { x: -999, y: -999, dx: 0, dy: 0 };
  const papers = data.ids.map((id, i) => [id, i]).filter(([id]) => !/^\d/.test(id)).map(([, i]) => i);

  // A place: centre, the half turn it stands in (as two edges), how solid, how grey.
  const o = new Float32Array(PARTS);
  const put = (x, y, z, w, h = w, alpha = 1, grey = 0, turn = 0) => {
    const c = Math.cos(turn), s = Math.sin(turn);
    o[0] = x; o[1] = y; o[2] = z; o[3] = w * c; o[4] = 0; o[5] = w * s; o[6] = 0; o[7] = h; o[8] = 0; o[9] = alpha; o[10] = grey;
  };
  // Where something has to be in space to show at a point of the screen from that depth.
  const seen = (sx, sy, z, w, h, alpha, grey, turn) => {
    const k = (EYE - z) / EYE;
    put(width / 2 + (sx - width / 2) * k, height / 2 + (sy - height / 2) * k, z, w, h, alpha, grey, turn);
  };
  const away = (i, box) => { const [a, b, c] = chance[i]; seen(a * width, box.y + b * box.h, -3000 - c * 800, 150, 150, 0); };

  const scenes = [
    // 0: everything you own, in no order, and the nearest to your words in front.
    (i, box) => {
      if (i >= FILES) return away(i, box);
      const [a, b, c, d] = chance[i], tall = width <= 820;
      const rank = state.asked ? state.asked.rank[i] : 99;
      const mx = tall ? width / 2 : width * 0.715, my = box.y + box.h * (tall ? 0.79 : 0.53);
      const unit = tall ? Math.min(width / 760, (box.h * 0.43) / 700) : Math.min((width * 0.54) / 800, (box.h * 0.9) / 760);
      if (rank === 0) return seen(mx, my, 60, 318 * unit);
      if (rank < 9) {
        const turn = ((rank - 1) / 8) * Math.PI * 2 - Math.PI / 2 + 0.2;
        return seen(mx + Math.cos(turn) * 316 * unit, my + Math.sin(turn) * 292 * unit, -rank * 8, (rank < 4 ? 168 : 138) * unit);
      }
      const z = -1250 - c * 2500, drift = Math.sin(time * 0.11 + d * 6.3) * 16;
      const sx = tall ? (a * 1.2 - 0.1) * width : mix(0.5, 1.05, a) * width;
      const sy = box.y + (tall ? mix(0.62, 1.02, b) * box.h : mix(160, box.h * 1.02, b));
      seen(sx + drift + pointer.dx * z * 0.012, sy + drift * 0.6 + pointer.dy * z * 0.008, z, (tall ? 130 : 210));
    },
    // 1: a wall, bent around you; the words light up what they mean.
    (i, box) => {
      if (i >= FILES) return away(i, box);
      const rows = width <= 820 ? 12 : 8, cols = FILES / rows, cell = (box.h / rows) * 0.95;
      const order = (i * 89) % FILES, col = order % cols, row = Math.floor(order / cols);
      const bend = 2.2, radius = (cols * cell) / bend, turn = ((col + 0.5) / cols - 0.5) * bend;
      const now = state.steps[state.step], hit = now && now.rank[i] < 9;
      const z = radius * (1 - Math.cos(turn)) * 0.8 + (hit ? 190 : -60);
      const y = box.y + (row + 0.75) * cell, x = Math.sin(turn) * radius, side = cell * (hit ? 1.75 : 0.94);
      put(width / 2 + (hit ? x * (width <= 820 ? 0.46 : 0.66) : x), hit ? mix(y, box.y + box.h * 0.46, 0.42) : y, z, side, side, 1, hit ? 0 : 1, hit ? turn * 0.6 : turn);
    },
    // 2: one document in hand, the others in the pile behind it.
    (i, box) => {
      const at = papers.indexOf(i);
      if (i >= FILES || at < 0) return away(i, box);
      if (i === state.warranty) return seen(box.x + box.w / 2, box.y + box.h / 2, 0, box.w);
      const n = at + 1;
      seen(box.x + box.w * (0.5 - 0.034 * n), box.y + box.h * (0.5 - 0.012 * n), -90 * n, box.w, box.w, 1, 0, 0);
    },
    // 3: a film, frame by frame, each as high as it was scored.
    (i, box) => {
      if (i < FILES) return away(i, box);
      const k = i - FILES, d = k - state.head, near = Math.min(1, Math.abs(d)), side_ = Math.sign(d);
      const score = data.film.score[k], big = Math.min(width * (width <= 820 ? 0.86 : 0.56), box.h * 1.08), low = big * 0.46;
      const w = mix(big, low, smooth(near)), base = box.y + box.h * (width <= 820 ? 0.9 : 0.84);
      const tall = width <= 820;
      // On a narrow screen the frames that are not in hand stand under it, side by side.
      const x = width / 2 + (tall ? d * 13 : side_ * smooth(near) * big * 0.6 + (d - side_ * near) * 38);
      const y = mix(box.y + big * 0.31, base - low * 0.28 - score * box.h * (tall ? 0.2 : 0.44), smooth(near));
      put(x, y, mix(0, -120, near), w, (w * 9) / 16, Math.abs(d) > 34 ? 0 : 1, score > 0.45 ? 0 : 0.75, -(tall ? 1 : side_) * smooth(near) * 1.02);
    },
    // 4: all of it goes into the window.
    (i, box) => {
      if (i >= FILES) return away(i, box);
      const order = (i * 89) % FILES, col = order % 20, row = Math.floor(order / 20);
      put(box.x + ((col + 0.5) / 20) * box.w, box.y + ((row + 0.5) / 12) * box.h, 0, box.w / 20 + 0.5, box.h / 12 + 0.5);
    },
    // 5: the map; what means the same is side by side.
    (i, box) => {
      if (i >= FILES) return away(i, box);
      const tall = width <= 820, tile = tall ? Math.min(box.w / 13.8, box.h / 25.5) * 1.2 : Math.min(box.w / 25.5, box.h / 13.8) * 0.96;
      const x = box.x + tile / 2 + data.map[i * 2 + (tall ? 1 : 0)] * (box.w - tile), y = box.y + tile / 2 + data.map[i * 2 + (tall ? 0 : 1)] * (box.h - tile);
      const near = state.picked && state.picked.rank[i] < 9, first = state.picked && !state.picked.rank[i];
      const dx = x - pointer.x, dy = y - pointer.y, close = Math.exp(-(dx * dx + dy * dy) / (tile * tile * 2.6));
      const lift = state.over < 0 ? 0 : close;
      put(x + dx * lift * 0.5, y + dy * lift * 0.5, 60 * lift + (first ? 140 : near ? 70 : 0), tile * (1 + 0.95 * lift + (first ? 1 : near ? 0.4 : 0)), tile * (1 + 0.95 * lift + (first ? 1 : near ? 0.4 : 0)), 1, state.picked && !near ? 0.85 : 0);
    },
    // 6: shut in one box, and the box stays here.
    (i, box) => {
      if (i >= 216) return i >= FILES ? away(i, box) : put(box.x + box.w / 2, box.y + box.h / 2, -300, 10, 10, 0);
      const face = Math.floor(i / 36), a = (i % 6) - 2.5, b = Math.floor((i % 36) / 6) - 2.5, edge = Math.min(box.w, box.h) * 0.56, t = edge / 6;
      const ry = time * 0.16 + state.turn, rx = 0.5;
      const cy = Math.cos(ry), sy = Math.sin(ry), cx = Math.cos(rx), sx = Math.sin(rx);
      const spin = (x, y, z) => { const X = x * cy + z * sy, Z = -x * sy + z * cy; return [X, y * cx - Z * sx, y * sx + Z * cx]; };
      const h = edge / 2;
      const [p, r, v] = [
        [[a * t, b * t, h], [t, 0, 0], [0, t, 0]], [[-a * t, b * t, -h], [-t, 0, 0], [0, t, 0]],
        [[h, b * t, -a * t], [0, 0, -t], [0, t, 0]], [[-h, b * t, a * t], [0, 0, t], [0, t, 0]],
        [[a * t, -h, b * t], [t, 0, 0], [0, 0, t]], [[a * t, h, -b * t], [t, 0, 0], [0, 0, -t]],
      ][face].map((q) => spin(...q));
      o.set([box.x + box.w / 2 + p[0], box.y + box.h / 2 + p[1], p[2] - h, ...r.map((q) => q * 0.965), ...v.map((q) => q * 0.965), 1, 0]);
    },
    // 7: the name, with every file on one of its strokes.
    (i, box) => {
      if (i >= FILES) return away(i, box);
      const unit = Math.min(box.w / NAME[2], box.h / NAME[3]);
      const [x, y] = name(i, (time * 0.012) % 1);
      put(box.x + (box.w - unit * NAME[2]) / 2 + (x - NAME[0]) * unit, box.y + (y - NAME[1]) * unit, random(i) * 30, unit * 0.235);
    },
    // 8: out of the way.
    away,
  ];

  const sections = [...document.querySelectorAll("[data-scene]")].map((el) => ({ el, scene: +el.dataset.scene, dark: "dark" in el.dataset, field: el.querySelector(".field") || el, top: 0, hold: 0 }));
  const css = getComputedStyle(document.documentElement);
  const rgb = (v) => { const hex = css.getPropertyValue(v).trim().slice(1); return [0, 2, 4].map((k) => parseInt(hex.slice(k, k + 2), 16) / 255); };
  const day = rgb("--ground"), night = rgb("--night");
  const now = new Float32Array(ALL * PARTS), from = new Float32Array(PARTS);
  const order = [...Array(ALL).keys()];
  let fresh = true, lastA = null, lastB = null, lastMorph = 0;

  const box = (s) => { const r = s.field.getBoundingClientRect(); return { x: r.x, y: r.y, w: r.width, h: r.height }; };

  function draw(dt) {
    if (!shown) return;
    let at = 0;
    sections.forEach((s, i) => {
      const r = s.el.getBoundingClientRect();
      s.moved = r.top - s.top;
      s.top = r.top;
      s.hold = clamp(-r.top / Math.max(1, r.height - height));
      if (r.top < height - 1) at = i;
    });
    const b = sections[at], a = sections[at - 1] || b;
    // The last one never reaches the top of the screen, so it is finished when the page is.
    const end = at === sections.length - 1 ? Math.max(0, height - b.el.offsetHeight) : 0;
    let morph = a === b ? 1 : clamp((height * 0.86 - b.top) / (height * 0.86 - end));
    if (still.matches) morph = morph > 0.5 ? 1 : 0;
    const boxA = box(a), boxB = box(b);
    if (!filmAsked && sections.some((s) => s.scene === 3 && s.top < height * 2.5 && s.top > -height * 3)) { filmAsked = true; film("pictures/film.webp", 8, 8, true).then(() => draw(0), () => {}); }

    told({ scene: morph > 0.5 ? b.scene : a.scene, hold: morph > 0.5 ? b.hold : a.hold, settled: morph >= 0.999 && b.top < end + 2 });
    const near = morph > 0.5 ? b.scene : a.scene;
    sharpen(near === 0 && state.asked ? state.asked.by[0] : near === 5 && state.picked ? state.picked.by[0] : near === 2 ? state.warranty : -1);
    // Scrolling carries the files with the page; only a change of place is smoothed.
    const jump = fresh || still.matches || dt === 0, carried = a === lastA && b === lastB ? mix(a.moved, b.moved, morph) : 0;
    lastA = a; lastB = b; lastMorph = morph;
    for (let i = 0; i < ALL; i++) {
      const lag = chance[i][3] * 0.34, w = smooth(clamp((morph - lag) / 0.66));
      if (w < 1) { scenes[a.scene](i, boxA); from.set(o); }
      if (w > 0) { scenes[b.scene](i, boxB); if (w < 1) for (let k = 0; k < PARTS; k++) o[k] = mix(from[k], o[k], w); }
      else o.set(from);
      // Beside plain text the files keep to their own section.
      if (a.scene === 8 || b.scene === 8) {
        const y = height / 2 + ((o[1] - height / 2) * EYE) / (EYE - o[2]);
        o[9] *= clamp((b.scene === 8 ? b.top - y : y - b.top) / 70);
      }
      const n = i * PARTS, go = jump ? 1 : 1 - Math.exp(-dt * (i >= FILES ? 14 : 5 + chance[i][2] * 4));
      now[n + 1] += carried;
      for (let k = 0; k < PARTS; k++) now[n + k] += (o[k] - now[n + k]) * go;
    }
    fresh = false;
    order.sort((x, y) => now[x * PARTS + 2] - now[y * PARTS + 2]);
    let count = 0;
    for (const i of order) {
      const n = i * PARTS;
      if (now[n + 9] < 0.01) continue;
      live.set([now[n], now[n + 1], now[n + 2], i, now[n + 3], now[n + 4], now[n + 5], now[n + 9], now[n + 6], now[n + 7], now[n + 8], now[n + 10]], count++ * 12);
    }
    // Each section brings its own ground in with it.
    const above = a.dark ? night : day, below = b.dark ? night : day, edge = Math.round(clamp(height - b.top, 0, height) * ratio);
    gl.clearColor(...above, 1);
    gl.clear(gl.COLOR_BUFFER_BIT);
    if (below !== above) {
      gl.enable(gl.SCISSOR_TEST);
      gl.scissor(0, 0, canvas.width, edge);
      gl.clearColor(...below, 1);
      gl.clear(gl.COLOR_BUFFER_BIT);
      gl.disable(gl.SCISSOR_TEST);
    }
    gl.uniform3fv(u.uAbove, above);
    gl.uniform3fv(u.uBelow, below);
    gl.uniform1f(u.uEdge, edge);
    gl.uniform1f(u.uBlur, 1);
    gl.bufferSubData(gl.ARRAY_BUFFER, 0, live, 0, count * 12);
    gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 4, count);
    drawn();
  }

  // What is under the pointer, nearest first.
  function under(x, y) {
    for (let k = order.length - 1; k >= 0; k--) {
      const i = order[k], n = i * PARTS;
      if (i >= FILES || now[n + 9] < 0.5) continue;
      const s = EYE / (EYE - now[n + 2]), cx = width / 2 + (now[n] - width / 2) * s, cy = height / 2 + (now[n + 1] - height / 2) * s;
      const w = Math.hypot(now[n + 3], now[n + 4], now[n + 5]) * s * 0.5, h = Math.hypot(now[n + 6], now[n + 7], now[n + 8]) * s * 0.5;
      if (Math.abs(x - cx) < w && Math.abs(y - cy) < h) return i;
    }
    return -1;
  }
  const where = (i) => {
    const n = i * PARTS, s = EYE / (EYE - now[n + 2]);
    return { x: width / 2 + (now[n] - width / 2) * s, y: height / 2 + (now[n + 1] - height / 2) * s, w: Math.hypot(now[n + 3], now[n + 4], now[n + 5]) * s };
  };

  state.turn = 0;
  addEventListener("resize", () => { size(); fresh = true; draw(0); });
  addEventListener("pointermove", (e) => { pointer.x = e.clientX; pointer.y = e.clientY; }, { passive: true });
  if (still.matches) {
    addEventListener("scroll", () => requestAnimationFrame(() => draw(0)), { passive: true });
  } else {
    let before = performance.now();
    const tick = (t) => {
      const dt = Math.min(0.05, (t - before) / 1000);
      before = t;
      time += dt;
      const px = pointer.x < 0 ? 0 : pointer.x / width - 0.5, py = pointer.x < 0 ? 0 : pointer.y / height - 0.5;
      pointer.dx += (px - pointer.dx) * (1 - Math.exp(-dt * 3)); pointer.dy += (py - pointer.dy) * (1 - Math.exp(-dt * 3));
      draw(dt);
      requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);
  }
  return { state, under, where, redraw: () => { if (still.matches) draw(0); } };
}
