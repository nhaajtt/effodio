// Who is in the photos: name a face once and its name finds every photo of that person; or give a sample photo
// and get the photos with a face like the one in it.

import * as api from "./api";
import { empty, heading } from "./albums";
import { Hit } from "./api";
import { t } from "./i18n";
import { report } from "./results";
import { h, icon, toast } from "./ui";

interface Face {
  face: number;
  name: string | null;
  crop: string | null;
}

interface Status {
  models: boolean;
  faces: number;
  people: number;
  scanned: number;
  photos: number;
}

interface People {
  named: { person: number; name: string; photos: number; faces: Face[] }[];
  unnamed: { photos: number; group: number[]; faces: Face[] }[];
}

const portrait = (face: Face) => (face.crop ? h("img.face", { alt: "", src: api.cacheUrl(face.crop), draggable: false }) : h("span.face"));

/** Who a card stands for: a named person, or a gathering of unnamed faces. */
type Who = { person: number } | { group: number[] };

/** Makes a card something to pick up and drop on another card, which makes the two one person. (Done with the
 *  pointer itself: the window takes file drops, which turns the browser's own dragging off.) */
function mergeable(card: HTMLElement, who: Who, merged: () => void): void {
  (card as HTMLElement & { who?: Who }).who = who;
  card.classList.add("mergeable");
  // A face is a picture, and a picture pressed and moved would be dragged off by the browser itself.
  card.addEventListener("dragstart", (event) => event.preventDefault());
  card.addEventListener("pointerdown", (down) => {
    if (down.button !== 0 || (down.target as HTMLElement).closest("input, .name-box, .remove, .rename")) return;
    let ghost: HTMLElement | null = null;
    let over: (HTMLElement & { who?: Who }) | null = null;
    const move = (event: PointerEvent) => {
      if (!ghost) {
        if (Math.hypot(event.clientX - down.clientX, event.clientY - down.clientY) < 7) return;
        ghost = card.cloneNode(true) as HTMLElement;
        ghost.classList.add("ghost");
        ghost.style.width = `${card.offsetWidth}px`;
        document.body.append(ghost);
        card.classList.add("lifted");
      }
      ghost.style.transform = `translate(${event.clientX - card.offsetWidth / 2}px, ${event.clientY - 40}px)`;
      const under = (document.elementFromPoint(event.clientX, event.clientY) as HTMLElement | null)?.closest<HTMLElement>(".mergeable") ?? null;
      const next = under && under !== card ? under : null;
      if (next !== over) {
        over?.classList.remove("over");
        over = next;
        over?.classList.add("over");
      }
    };
    const up = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      window.removeEventListener("pointercancel", up);
      card.classList.remove("lifted");
      over?.classList.remove("over");
      if (!ghost) return;
      ghost.remove();
      // The click that ends a drag isn't a click on the card.
      card.addEventListener("click", stop, true);
      setTimeout(() => card.removeEventListener("click", stop, true), 0);
      if (over?.who) {
        api.ask({ op: "people_merge", from: who, into: over.who, label: t("people.person") }).then(() => {
          toast(t("people.merged"));
          merged();
        }, report);
      }
    };
    const stop = (event: Event) => event.stopImmediatePropagation();
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
    window.addEventListener("pointercancel", up);
  });
}

/** A box to type a name in; `save` gets the name when Enter or the button is pressed. */
function nameBox(save: (name: string) => void, value = ""): HTMLElement {
  const input = h("input", { type: "text", placeholder: t("people.name"), value, spellcheck: false });
  const go = () => {
    const name = input.value.trim();
    if (name) save(name);
  };
  input.addEventListener("keydown", (event) => {
    event.stopPropagation();
    if (event.key === "Enter") go();
  });
  return h("div.name-box", input, h("button.button.primary", { onclick: go }, t("people.save")));
}

export async function mountPeople(container: HTMLElement, actions: { search(query: string): void; byFace(path: string): void }): Promise<void> {
  const body = h("div");
  container.replaceChildren(h("div.scroll", heading(t("people.title"), t("people.body")), body));

  const draw = async () => {
    const settings = await api.getConfig();
    const status = await api.ask<Status>({ op: "faces_status" });
    if (!settings.faces || !status.models) {
      const turnOn = h("button.button.primary", { type: "button" }, t("people.on"));
      turnOn.addEventListener("click", async () => {
        turnOn.disabled = true;
        turnOn.textContent = t("people.working");
        try {
          await api.ask({ op: "faces_enable" });
          await api.setConfig({ ...(await api.getConfig()), faces: true });
          await api.indexNow();
          await draw();
        } catch (error) {
          report(error);
          turnOn.disabled = false;
          turnOn.textContent = t("people.on");
        }
      });
      body.replaceChildren(h("section.offer", h("h2", t("people.off")), h("p", t("people.offBody")), turnOn));
      return;
    }
    const people = await api.ask<People>({ op: "people" });
    const sample = h("button.button", { type: "button" }, t("people.sample"));
    sample.addEventListener("click", async () => {
      const path = await api.pickExample();
      if (path) actions.byFace(path);
    });
    const wipe = h("button.plain", { type: "button" }, t("people.wipe"));
    wipe.addEventListener("click", async () => {
      // A second press within a few seconds does it: this can't be undone.
      if (wipe.dataset.armed !== "1") {
        wipe.dataset.armed = "1";
        wipe.textContent = t("people.wipeSure");
        setTimeout(() => {
          wipe.dataset.armed = "";
          wipe.textContent = t("people.wipe");
        }, 4000);
        return;
      }
      await api.ask({ op: "faces_wipe" });
      await api.setConfig({ ...(await api.getConfig()), faces: false });
      await draw();
    });
    const bar = h("div.people-bar", h("p", t("people.progress", { done: status.scanned, total: status.photos })), h("span.grow"), wipe, sample);
    const parts: HTMLElement[] = [bar];
    if (people.named.length) {
      parts.push(
        h(
          "section.crowd",
          h("h2", t("people.named")),
          h(
            "div.people.named",
            ...people.named.map((person) => {
              const forget = h("span.remove", { title: t("people.forget") }, icon("close", 15));
              forget.addEventListener("click", (event) => {
                event.stopPropagation();
                api.ask({ op: "person_forget", person: person.person }).then(draw, report);
              });
              const name = h("b", person.name);
              const rename = h("span.rename", { title: t("people.rename") }, icon("pencil", 15));
              const card = h(
                "button.person",
                { onclick: () => actions.search(`person:"${person.name}"`) },
                h("div.faces", ...person.faces.slice(0, 3).map(portrait)),
                name,
                h("span", t(person.photos === 1 ? "people.photo" : "people.photos", { n: person.photos })),
                rename,
                forget,
              );
              rename.addEventListener("click", (event) => {
                event.stopPropagation();
                const box = nameBox((next) => void api.ask({ op: "person_rename", person: person.person, name: next }).then(draw, report), person.name);
                box.addEventListener("click", (inner) => inner.stopPropagation());
                name.replaceWith(box);
                box.querySelector("input")?.select();
              });
              mergeable(card, { person: person.person }, () => void draw());
              return card;
            }),
          ),
        ),
      );
    }
    if (people.unnamed.length) {
      parts.push(
        h(
          "section.crowd",
          h("header", h("h2", t("people.unnamed")), h("p", t("people.mergeHint"))),
          h(
            "div.people",
            ...people.unnamed.map((group) => {
              const card = h(
                "div.person",
                h("div.faces", ...group.faces.slice(0, 3).map(portrait)),
                h("span", t(group.photos === 1 ? "people.photo" : "people.photos", { n: group.photos })),
                nameBox((name) => {
                  api.ask<{ spread: number }>({ op: "face_name", face: group.group[0], name, group: group.group }).then((result) => {
                    toast(t("people.spread", { n: result.spread }));
                    void draw();
                  }, report);
                }),
              );
              mergeable(card, { group: group.group }, () => void draw());
              return card;
            }),
          ),
        ),
      );
    }
    if (!people.named.length && !people.unnamed.length) parts.push(empty(t("people.none")));
    body.replaceChildren(...parts);
  };

  try {
    await draw();
  } catch (error) {
    report(error);
  }
}

/** Under a photo's preview: the faces in it. A face without a name can be given one here. */
export function facesOf(hit: Hit): HTMLElement | null {
  if (hit.kind !== "image") return null;
  const row = h("div.faces-row");
  const draw = async () => {
    const settings = await api.getConfig();
    if (!settings.faces) return;
    const { faces } = await api.ask<{ faces: Face[] }>({ op: "faces_of", file: hit.file });
    row.replaceChildren(
      ...faces.map((face) => {
        const label = h("span", face.name ?? t("face.who"));
        const chip = h("button.face-chip", { type: "button", title: face.name ?? t("face.who") }, portrait(face), label);
        chip.addEventListener("click", () => {
          const box = nameBox((name) => {
            api.ask<{ spread: number }>({ op: "face_name", face: face.face, name }).then((result) => {
              toast(t("people.spread", { n: result.spread }));
              void draw();
            }, report);
          }, face.name ?? "");
          chip.replaceWith(box);
          box.querySelector("input")?.focus();
        });
        return chip;
      }),
    );
  };
  draw().catch(() => {});
  return row;
}
