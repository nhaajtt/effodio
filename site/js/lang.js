// Both languages are in the page; CSS shows one. This switches, and fills the few attributes that need words too.
const root = document.documentElement;
export const lang = () => (root.lang === "vi" ? "vi" : "en");
export const say = (en, vi) => (lang() === "vi" ? vi : en);

const changed = [];
export const onLang = (run) => { changed.push(run); run(); };

const TITLE = { en: "Effodio: describe a file, and it finds it", vi: "Effodio: tả file ra, nó tìm thấy cho bạn" };
const button = document.getElementById("language");

function apply() {
  document.title = TITLE[lang()];
  button.textContent = lang() === "vi" ? "English" : "Tiếng Việt";
  button.lang = lang() === "vi" ? "en" : "vi";
  for (const el of document.querySelectorAll("[data-en]")) {
    const words = el.dataset[lang()];
    const name = el.dataset.attr;
    if (name) el.setAttribute(name, words); else el.textContent = words;
  }
  for (const run of changed) run();
}

button.addEventListener("click", () => {
  root.lang = lang() === "vi" ? "en" : "vi";
  try { localStorage.setItem("lang", root.lang); } catch {}
  apply();
});
apply();
