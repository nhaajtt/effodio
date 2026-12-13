// The search box, the steps on the wall, the two films, the map and the form.
import { lang, say, onLang } from "./lang.js";
import { load } from "./search.js";
import { field, still } from "./field.js";

const $ = (id) => document.getElementById(id);
const FILES = 240;

// Headings and pictures come up as they are reached.
if (!still.matches) {
  const waiting = new Map();
  const reveal = (seen, entries) => {
    let n = 0;
    for (const { target, isIntersecting } of entries) {
      if (!isIntersecting) continue;
      seen.unobserve(target);
      for (const el of waiting.get(target)) { el.style.setProperty("--late", n++); el.classList.add("open"); }
    }
  };
  const seen = new IntersectionObserver((entries) => reveal(seen, entries), { rootMargin: "0px 0px -6% 0px" });
  // Small text waits until the files have left its place.
  const later = new IntersectionObserver((entries) => reveal(later, entries), { rootMargin: "100% 0px -60% 0px" });
  for (const el of document.querySelectorAll("main :is(h1, h2, h3, .lede, .go, .terms, #ask, .over p, .words > p, .words li, .spot p, .spot img, .more p, .more img, .install p, .command, .picks, #feedback-form)")) {
    if (el.closest(".hero")) el.style.transitionDuration = ".6s";
    el.classList.add("shut");
    // A picture that is still covered has no area of its own to be seen by, so its place stands in for it.
    const place = el.tagName === "IMG" ? el.parentElement : el;
    waiting.set(place, [...(waiting.get(place) || []), el]);
    (el.matches(".stage .over p") ? later : seen).observe(place);
  }
}

const playing = (video, on) => { if (still.matches) return; if (on && video.paused) video.play().catch(() => {}); else if (!on && !video.paused) video.pause(); };
const film = $("film"), clip = $("clip");
new IntersectionObserver(([entry]) => playing(film, entry.isIntersecting), { threshold: 0.2 }).observe(film);

// It plays like a picture that moves; a click holds it still.
film.addEventListener("click", () => { if (film.paused) film.play().catch(() => {}); else film.pause(); });

// This is a Windows program: say so on a Mac or a Linux machine, before anyone pastes the line there.
const agent = navigator.userAgent, phone = /Android|iPhone|iPad/.test(agent) || (/Mac/.test(agent) && navigator.maxTouchPoints > 1);
const other = phone ? "" : /Mac/.test(agent) ? "Mac" : /Win/.test(agent) ? "" : /Linux|X11/.test(agent) ? "Linux" : "";
onLang(() => {
  if (phone) $("how").textContent = say("One command installs it on your Windows PC. Free.", "Một dòng lệnh là cài xong trên máy Windows. Miễn phí.");
  else if (other) $("how").textContent = say(`You're on ${other === "Mac" ? "a Mac" : "Linux"}. Effodio runs on Windows 10 and 11: install it there.`, `Bạn đang dùng ${other}. Effodio chạy trên Windows 10 và 11, hãy cài nó ở đó.`);
});

for (const copy of document.querySelectorAll(".copy")) {
  const line = copy.previousElementSibling;
  let copied = 0;
  const label = () => { copy.textContent = copied ? say("Copied", "Đã chép") : say("Copy", "Sao chép"); };
  onLang(label);
  copy.addEventListener("click", async () => {
    try { await navigator.clipboard.writeText(line.textContent); } catch { getSelection().selectAllChildren(line); return; }
    clearTimeout(copied);
    copied = setTimeout(() => { copied = 0; label(); }, 1800);
    label();
  });
}

// On a phone: hand the address over to the computer that will run it.
$("share").addEventListener("click", async () => {
  const url = "https://effodio.nhaajt.com/";
  try {
    if (navigator.share) await navigator.share({ title: "Effodio", url });
    else { await navigator.clipboard.writeText(url); $("how").textContent = say("Link copied.", "Đã chép link."); }
  } catch (error) {
    if (error.name !== "AbortError") $("how").textContent = "effodio.nhaajt.com";
  }
});

const form = $("feedback-form"), note = $("feedback-note"), send = $("send");
const NOTES = {
  first: ["Only what you write here is sent, with the version number.", "Chỉ những gì bạn viết ở đây được gửi đi, kèm số phiên bản."],
  sending: ["Sending…", "Đang gửi…"],
  thanks: ["Sent. Thank you.", "Đã gửi. Cảm ơn bạn."],
  failed: ["That didn't go through. Try again in a while.", "Chưa gửi được. Bạn thử lại sau nhé."],
  many: ["That is enough for today. Thank you.", "Hôm nay như vậy là đủ rồi. Cảm ơn bạn."],
};
let state = "first";
const tell = (next) => { if (next) state = next; note.textContent = say(...NOTES[state]); };
onLang(() => tell());
form.addEventListener("submit", async (event) => {
  event.preventDefault();
  send.disabled = true;
  tell("sending");
  let result = "failed";
  try {
    const reply = await fetch("/api/feedback", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({
        text: form.elements.text.value, contact: form.elements.contact.value, language: lang(),
        version: new URLSearchParams(location.search).get("v") || "",
      }),
    });
    if (reply.ok) { result = "thanks"; form.reset(); } else if (reply.status === 429) result = "many";
  } catch {}
  tell(result);
  send.disabled = false;
});

$("ask").addEventListener("submit", (event) => event.preventDefault());
// Without 3D the sections show flat pictures instead.
const flat = () => document.documentElement.classList.add("flat");
load().then(begin, flat);

function begin(data) {
  const sections = new Map([...document.querySelectorAll("[data-scene]")].filter((el) => el.dataset.scene !== "8").map((el) => [+el.dataset.scene, el]));
  const steps = [...document.querySelectorAll(".asks li")];
  const clock = $("clock"), name = $("name"), spot = $("spot"), picks = [...document.querySelectorAll("#picks button")];
  let now = { scene: 0 }, stage = null, shownStep = -1;

  const told = (next) => {
    now = next;
    if (!stage) return;
    for (const [scene, el] of sections) el.classList.toggle("settled", scene === next.scene && next.settled);
    if (next.scene === 1) {
      const step = Math.min(steps.length - 1, Math.floor(next.hold * steps.length));
      stage.state.step = step;
      if (step !== shownStep) { shownStep = step; steps.forEach((li, i) => li.classList.toggle("on", i === step)); }
    }
    if (next.scene === 3) {
      const t = Math.min(1, next.hold / 0.62);
      stage.state.head = (1 - (1 - t) ** 2) * data.film.best;
      const s = Math.round(stage.state.head * data.film.step);
      clock.value = `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
    }
  };
  // Once the files stand in their new places, the film and the names go where they are.
  const drawn = () => {
    if (!stage) return;
    const there = now.scene === 3 && now.settled && now.hold > 0.66;
    clip.classList.toggle("on", there);
    if (there) {
      const at = stage.where(FILES + data.film.best), home = clip.parentElement.getBoundingClientRect();
      clip.style.width = `${at.w}px`;
      clip.style.height = `${(at.w * 9) / 16}px`;
      clip.style.transform = `translate(${at.x - at.w / 2 - home.x}px, ${at.y - (at.w * 9) / 32 - home.y}px)`;
    }
    playing(clip, there);
    follow();
  };

  const place = (el, i, under) => {
    const at = stage.where(i), wide = el.offsetWidth;
    const x = Math.min(innerWidth - wide - 8, Math.max(8, at.x - wide / 2));
    const y = at.y + at.w / 2 + under, low = y > innerHeight - 120 && el === spot;
    el.style.transform = `translate(${x}px, ${low ? at.y - at.w / 2 - under - el.offsetHeight : y}px)`;
  };
  function follow() {
    const first = now.scene === 0 && scrollY < innerHeight * 0.12 && stage.state.asked ? stage.state.asked.by[0] : -1;
    name.classList.toggle("on", first >= 0);
    if (first >= 0) { if (name.textContent !== data.names[first]) name.textContent = data.names[first]; place(name, first, 9); }
    const chosen = now.scene === 5 && now.settled ? (stage.state.over >= 0 ? stage.state.over : stage.state.picked ? stage.state.picked.by[0] : -1) : -1;
    spot.classList.toggle("on", chosen >= 0);
    if (chosen >= 0) { if (spot.textContent !== data.names[chosen]) spot.textContent = data.names[chosen]; place(spot, chosen, 5); }
  }

  stage = field({ data, told, drawn });
  if (!stage) return flat();

  const read = () => {
    stage.state.steps = steps.map((li) => data.find(li.dataset[lang() === "vi" ? "askVi" : "askEn"]));
    stage.redraw();
  };
  onLang(read);

  // The box: it types a few things by itself until somebody else does.
  const query = $("query"), said = $("said");
  const SAMPLES = {
    en: ["hot air balloons at sunset", "what the warranty says about water damage", "stars over a tent", "someone playing guitar", "hoa don tien nuoc", "a spiral staircase", "a birthday cake", "moving the launch to Thursday"],
    vi: ["khinh khí cầu lúc hoàng hôn", "bảo hành nói gì khi máy vào nước", "chó trong tuyết", "hoa don tien nuoc", "bánh sinh nhật", "xe cũ rỉ sét", "ghi chú về quang hợp", "lỗi đồng bộ"],
  };
  let mine = false, sample = 0, timer = 0;
  const look = (text) => { const found = data.find(text); if (found) stage.state.asked = found; stage.redraw(); return found; };
  const speak = (kind, extra) => {
    said.className = kind;
    said.textContent = kind === "lost"
      ? say("This page knows only a small dictionary. The app reads any sentence.", "Trang này chỉ biết một từ điển nhỏ. App thì hiểu mọi câu.")
      : kind === "like" ? say(`More like ${extra}.`, `Những file giống ${extra}.`) : say("Type what you remember, or click a picture for more like it.", "Gõ điều bạn nhớ, hoặc bấm một tấm để tìm thêm tấm giống vậy.");
  };
  let spoken = ["first"];
  onLang(() => speak(...spoken));
  const say_ = (...what) => { spoken = what; speak(...what); };

  function demo() {
    clearTimeout(timer);
    if (mine) return;
    const list = SAMPLES[lang()], text = list[sample % list.length];
    look(text);
    if (still.matches) { query.placeholder = text; return; }
    let n = 0;
    const type = () => {
      if (mine) return;
      query.placeholder = text.slice(0, ++n) || " ";
      timer = setTimeout(n < text.length ? type : () => { sample++; demo(); }, n < text.length ? 34 : 4200);
    };
    timer = setTimeout(type, 60);
  }
  onLang(() => { sample = 0; demo(); });
  const take = () => { if (!mine) { mine = true; clearTimeout(timer); query.placeholder = say("Type what you remember", "Gõ điều bạn nhớ"); } };
  query.addEventListener("focus", take);
  query.addEventListener("input", () => {
    take();
    if (!query.value.trim()) return say_("first");
    say_(look(query.value) ? "first" : "lost");
  });

  const hold = (el) => el && !el.closest("a, button, input, textarea, label");
  let downAt = null;
  addEventListener("pointermove", (event) => {
    const free = hold(event.target);
    const over = free && (now.scene === 0 || now.scene === 5) ? stage.under(event.clientX, event.clientY) : -1;
    stage.state.over = now.scene === 5 ? over : -1;
    document.documentElement.classList.toggle("hand", over >= 0 && (now.scene === 5 || stage.where(over).w > 90));
  }, { passive: true });
  addEventListener("pointerdown", (event) => { downAt = [event.clientX, event.clientY]; }, { passive: true });
  addEventListener("click", (event) => {
    if (!hold(event.target) || !downAt || Math.hypot(event.clientX - downAt[0], event.clientY - downAt[1]) > 8) return;
    const i = stage.under(event.clientX, event.clientY);
    if (now.scene === 0 && i >= 0 && stage.where(i).w > 90) {
      take();
      query.value = "";
      stage.state.asked = data.like(i);
      say_("like", data.names[i]);
    } else if (now.scene === 5) {
      stage.state.picked = i >= 0 && !(stage.state.picked && stage.state.picked.by[0] === i) ? data.like(i) : null;
      picks.forEach((b) => b.setAttribute("aria-pressed", "false"));
    } else return;
    stage.redraw();
  });
  picks.forEach((button) => {
    button.setAttribute("aria-pressed", "false");
    button.addEventListener("click", () => {
      const on = button.getAttribute("aria-pressed") !== "true";
      picks.forEach((b) => b.setAttribute("aria-pressed", String(b === button && on)));
      stage.state.over = -1;
      stage.state.picked = on ? data.find(button.dataset[lang() === "vi" ? "findVi" : "findEn"]) : null;
      stage.redraw();
    });
  });
}
