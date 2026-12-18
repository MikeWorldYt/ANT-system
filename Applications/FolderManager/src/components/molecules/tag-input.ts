// Chips of a worknode's tags or owners: a read-only list, and the input where they are typed and removed.
import { el } from "../dom";
import { textInput } from "../atoms/text-input";
import { tagLabel } from "../../services/store/node-info";

// Tags are stored lowercase, while owners are names and keep the case they were typed in.
export interface ChipKind {
  noun: string;
  list: string;
  clean(text: string): string;
  label(value: string): string;
}
export const TAG_CHIPS: ChipKind = { noun: "tag", list: "Tags", clean: (text) => text.trim().toLowerCase(), label: tagLabel };
export const OWNER_CHIPS: ChipKind = { noun: "owner", list: "Owners", clean: (text) => text.trim(), label: (value) => value };

const chip = (text: string, ...extra: HTMLElement[]) => el("span", { class: "search-chip tag-chip" }, el("span", { class: "chip-value" }, text), ...extra);

export const tagList = (tags: string[], kind = TAG_CHIPS): HTMLElement => el("ul", { class: "tag-chips", "aria-label": kind.list }, ...tags.map((tag) => el("li", {}, chip(kind.label(tag)))));

export interface TagInput {
  element: HTMLElement;
  input: HTMLInputElement;
  // Takes the text still being typed as one more tag, as the backend would clean it.
  commit(): string[];
  // The tags as commit() would return them, without touching the input.
  current(): string[];
  reset(next: string[]): void;
}

export function tagInput(initial: string[], attrs: Record<string, string>, known?: (prefix: string) => Promise<string[]>, kind = TAG_CHIPS): TagInput {
  const tags = [...initial];
  const has = (value: string) => tags.some((tag) => tag.toLowerCase() === value.toLowerCase());
  const input = textInput({ class: "tag-field", placeholder: `Add a ${kind.noun}`, ...attrs });
  const choices = el("div", { class: "owner-choices", hidden: "" });
  const element = el("div", { class: "tag-input" }, input, choices);

  const draw = () => {
    element.querySelectorAll(".tag-chip").forEach((c) => c.remove());
    for (const tag of tags) {
      const remove = el("button", { type: "button", class: "chip-x", "aria-label": `Remove ${kind.noun} ${kind.label(tag)}` }, "×");
      remove.addEventListener("click", () => {
        tags.splice(tags.indexOf(tag), 1);
        draw();
        input.focus();
      });
      element.insertBefore(chip(kind.label(tag), remove), input);
    }
  };
  const add = (text: string) => {
    const tag = kind.clean(text);
    if (tag && !has(tag)) tags.push(tag);
  };

  // The values the storage already uses, so the same one is not typed in several spellings.
  let asked = 0;
  async function offer(): Promise<void> {
    if (!known) return;
    const mine = ++asked;
    const found = await known(kind.clean(input.value)).catch(() => []);
    if (mine !== asked) return;
    const options: string[] = [];
    for (const t of found.map(kind.clean)) if (t && !has(t) && !options.some((o) => o.toLowerCase() === t.toLowerCase())) options.push(t);
    options.splice(6);
    choices.hidden = options.length === 0;
    choices.replaceChildren(...options.map((tag) => {
      const choice = el("button", { type: "button", class: "owner-choice" }, kind.label(tag));
      choice.addEventListener("mousedown", (ev) => ev.preventDefault());
      choice.addEventListener("click", () => {
        add(tag);
        input.value = "";
        choices.hidden = true;
        draw();
        input.focus();
      });
      return choice;
    }));
  }
  input.addEventListener("input", () => void offer());
  input.addEventListener("focus", () => void offer());
  input.addEventListener("blur", () => { asked++; choices.hidden = true; });

  // A comma ends a tag, typed or pasted; what follows the last one stays in the input.
  input.addEventListener("input", () => {
    if (!input.value.includes(",")) return;
    const parts = input.value.split(",");
    input.value = parts.pop() ?? "";
    parts.forEach(add);
    draw();
  });
  // Runs before the panel's own Enter handler, which saves; an Enter that adds a tag must not reach it.
  input.addEventListener("keydown", (ev) => {
    if (ev.key === "Enter" && input.value.trim() !== "") {
      ev.preventDefault();
      ev.stopImmediatePropagation();
      add(input.value);
      input.value = "";
      draw();
    } else if (ev.key === "Backspace" && input.value === "" && tags.length > 0) {
      tags.pop();
      draw();
    }
  });
  element.addEventListener("click", (ev) => { if (ev.target === element) input.focus(); });
  draw();
  return {
    element,
    input,
    current() {
      const pending = kind.clean(input.value);
      return pending && !has(pending) ? [...tags, pending] : [...tags];
    },
    reset(next) {
      tags.splice(0, tags.length, ...next);
      input.value = "";
      draw();
    },
    commit() {
      add(input.value);
      input.value = "";
      return [...tags];
    },
  };
}
