// Filter chips of the search box and the parsing of the `key:value` token being typed.
import { el } from "../dom";

export interface Chip {
  key: string;
  value: string;
  label: string;
  // Typed and closed with a comma or Enter instead of picked, so it matches as a term, not a whole value or path.
  typed?: boolean;
  // The folder the box searches in, kept apart from the filters the user picks.
  scope?: boolean;
}

// The open `key:partial` at the end of the input; as in chat apps, a space after the colon or inside the value keeps it open until a suggestion is picked.
const TOKEN = /(?:^|\s)([A-Za-z]+):\s*([^:]*)$/;

// Picked values are sent whole (`=`), and quoted so spaces survive the tokenizer.
export function chipQuery(c: Chip): string {
  if (c.key === "") return `"${c.value}"`;
  if (c.key === "in" || c.key === "exclude") return `${c.key}:"${c.typed ? "" : "/"}${c.value}"`;
  return `${c.key}:"${c.typed ? "" : "="}${c.value}"`;
}

export function splitToken(value: string): { before: string; key: string; partial: string } | null {
  const m = TOKEN.exec(value);
  return m ? { before: value.slice(0, m.index), key: (m[1] ?? "").toLowerCase(), partial: (m[2] ?? "").trimEnd() } : null;
}

// Keys that take several values, typed one after another with commas.
export const LISTS = ["exclude", "ext", "kind"];

// Values of one list key typed in a row share a chip, and its × removes them all.
export function renderChips(field: HTMLElement, input: HTMLElement, chips: Chip[], onChange: () => void): void {
  field.querySelectorAll(".search-chip").forEach((c) => c.remove());
  chips.forEach((first, i) => {
    const listed = LISTS.includes(first.key);
    if (listed && chips[i - 1]?.key === first.key) return;
    let end = i + 1;
    while (listed && chips[end]?.key === first.key) end++;
    const chip = { ...first, label: chips.slice(i, end).map((c) => c.label).join(", ") };
    const remove = el("button", { type: "button", class: "chip-x", "aria-label": `Remove ${chip.key ? `${chip.key}: ` : ""}${chip.label}`, tabindex: "-1" }, "×");
    remove.addEventListener("click", () => {
      chips.splice(i, end - i);
      renderChips(field, input, chips, onChange);
      onChange();
    });
    field.insertBefore(el("span", { class: "search-chip" }, ...(chip.key ? [el("span", { class: "chip-key" }, `${chip.key}:`)] : []), el("span", { class: "chip-value" }, chip.label), remove), input);
  });
}
