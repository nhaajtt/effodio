// The search on this page. Every word and every file has 64 numbers, worked out beforehand with the model the app
// uses; here they are only multiplied. The app itself reads whole sentences, and your own files.
const WIDTH = 64;
const SKIP = new Set("a an the of on in at to is with and or my that this for by from it some what does do say says about near next i me was were there over under into are be has have un các một cái con những của và ở trong trên với tôi là có thì cho về đang được khi nào gì nói lúc bị".split(" "));
const plain = (text) => text.toLowerCase().replace(/đ/g, "d").normalize("NFD").replace(/[̀-ͯ]/g, "");

const get = async (name, kind) => {
  const reply = await fetch(`data/${name}`);
  if (!reply.ok) throw new Error(name);
  return reply[kind]();
};

export async function load() {
  const [items, list, w, f] = await Promise.all([get("items.json", "json"), get("words.txt", "text"), get("words.bin", "arrayBuffer"), get("items.bin", "arrayBuffer")]);
  const words = new Int8Array(w), files = new Int8Array(f), count = files.length / WIDTH;
  const exact = new Map(), bare = new Map();
  list.split(/\r?\n/).forEach((word, i) => {
    exact.set(word, i);
    if (!bare.has(plain(word))) bare.set(plain(word), i);
  });

  function word(text, alone) {
    if (exact.has(text)) return exact.get(text);
    if (alone) for (const other of [text.replace(/s$/, ""), text + "s", text.replace(/ing$/, ""), text.replace(/ing$/, "e"), text.replace(/ed$/, "")]) if (exact.has(other)) return exact.get(other);
    // Typed without accents it may be any of them; typed with accents it is that word or none.
    return text === plain(text) ? bare.get(text) : undefined;
  }

  // The longest known phrases first: "hot air balloon" before "hot".
  function read(text) {
    const parts = text.toLowerCase().normalize("NFC").match(/[\p{L}\p{N}'-]+/gu) || [];
    const found = [];
    for (let i = 0; i < parts.length;) {
      let used = 1;
      for (let n = Math.min(5, parts.length - i); n > 0; n--) {
        const phrase = parts.slice(i, i + n).join(" ");
        if (n === 1 && SKIP.has(phrase)) continue;
        const at = word(phrase, n === 1);
        if (at !== undefined) { found.push([at, n]); used = n; break; }
      }
      i += used;
    }
    return found;
  }

  const order = (score) => {
    const rank = new Uint16Array(count), by = [...score.keys()].sort((a, b) => score[b] - score[a]);
    by.forEach((file, place) => { rank[file] = place; });
    return { rank, by };
  };
  const against = (q, unit) => {
    const score = new Float32Array(count);
    for (let i = 0; i < count; i++) {
      let sum = 0, size = 0;
      for (let k = 0; k < WIDTH; k++) { const v = files[i * WIDTH + k]; sum += v * q[k]; size += v * v; }
      score[i] = unit ? sum / Math.sqrt(size || 1) : sum;
    }
    return score;
  };

  return {
    ...items,
    count,
    // The files nearest to some words, or nothing when none of the words are known here.
    find(text) {
      const found = read(text);
      if (!found.length) return null;
      const q = new Float32Array(WIDTH);
      for (const [at, n] of found) {
        let size = 0;
        for (let k = 0; k < WIDTH; k++) size += words[at * WIDTH + k] ** 2;
        const weight = (1 + 0.4 * (n - 1)) / Math.sqrt(size || 1);
        for (let k = 0; k < WIDTH; k++) q[k] += words[at * WIDTH + k] * weight;
      }
      return order(against(q, false));
    },
    like: (file) => {
      const score = against(files.subarray(file * WIDTH, (file + 1) * WIDTH), true);
      score[file] = Infinity;
      return order(score);
    },
  };
}
