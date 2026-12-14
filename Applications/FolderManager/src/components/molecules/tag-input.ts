// Chips of a worknode's tags: a read-only list, and the input where they are typed and removed.
import { el } from "../dom";
import { textInput } from "../atoms/text-input";
import { tagLabel } from "../../services/store/node-info";

const chip = (tag: string, ...extra: HTMLElement[]) => el("span", { class: "search-chip tag-chip" }, el("span", { class: "chip-value" }, tagLabel(tag)), ...extra);

export const tagList = (tags: string[]): HTMLElement => el("ul", { class: "tag-chips", "aria-label": "Tags" }, ...tags.map((tag) => el("li", {}, chip(tag))));

export interface TagInput {
  element: HTMLElement;
  input: HTMLInputElement;
  // Takes the text still being typed as one more tag, as the backend would clean it.
  commit(): string[];
  // The tags as commit() would return them, without touching the input.
  current(): string[];
  reset(next: string[]): void;
}

export function tagInput(initial: string[], attrs: Record<string, string>, known?: (prefix: string) => Promise<string[]>): TagInput {
  const tags = [...initial];
  const input = textInput({ class: "tag-field", placeholder: "Add a tag", ...attrs });
  const choices = el("div", { class: "owner-choices", hidden: "" });
  const element = el("div", { class: "tag-input" }, input, choices);

  const draw = () => {
    element.querySelectorAll(".tag-chip").forEach((c) => c.remove());
    for (const tag of tags) {
      const remove = el("button", { type: "button", class: "chip-x", "aria-label": `Remove tag ${tagLabel(tag)}` }, "×");
      remove.addEventListener("click", () => {
        tags.splice(tags.indexOf(tag), 1);
        draw();
        input.focus();
      });
      element.insertBefore(chip(tag, remove), input);
    }
  };
  const add = (text: string) => {
    const tag = text.trim().toLowerCase();
    if (tag && !tags.includes(tag)) tags.push(tag);
  };

  // The tags the storage already uses, so the same one is not typed in several spellings.
  let asked = 0;
  async function offer(): Promise<void> {
    if (!known) return;
    const mine = ++asked;
    const found = await known(input.value.trim().toLowerCase()).catch(() => []);
    if (mine !== asked) return;
    const options = [...new Set(found.map((t) => t.toLowerCase()))].filter((t) => !tags.includes(t)).slice(0, 6);
    choices.hidden = options.length === 0;
    choices.replaceChildren(...options.map((tag) => {
      const choice = el("button", { type: "button", class: "owner-choice" }, tagLabel(tag));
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
      const pending = input.value.trim().toLowerCase();
      return pending && !tags.includes(pending) ? [...tags, pending] : [...tags];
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
