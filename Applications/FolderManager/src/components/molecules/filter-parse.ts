// Turns the `key:value` filters of a pasted or saved query back into chips, the inverse of `chipQuery`.
import { DATE_KEYS, FILTERS, dateLabel, mainKey } from "./filter-options";
import { LISTS, type Chip } from "./search-chips";

// Only `in:` and `exclude:` pick a path; every other picked value goes to the search as typed.
export const PATH_KEYS = ["in", "exclude"];
export const DB_VALUE_KEYS = ["status", "owner", "tag"];

const KNOWN = new Set(FILTERS.map(([key]) => key));
const TOKEN = /(^|\s)([A-Za-z]+):(?:"([^"]*)"|(\S+))/g;

export function parseFilters(text: string): { chips: Chip[]; rest: string } {
  const chips: Chip[] = [];
  const rest = text.replace(TOKEN, (whole: string, lead: string, name: string, quoted: string | undefined, bare: string | undefined) => {
    const lower = name.toLowerCase();
    if (!KNOWN.has(lower)) return whole;
    const key = mainKey(lower);
    const raw = quoted ?? bare ?? "";
    const path = PATH_KEYS.includes(key);
    const picked = path ? raw.startsWith("/") : DB_VALUE_KEYS.includes(key) && raw.startsWith("=");
    const value = picked ? raw.slice(1) : raw;
    if (!value) return whole;
    const label = path && picked ? (value.split("/").pop() ?? value) : DATE_KEYS.includes(key) ? dateLabel(value) : value;
    chips.push({ key, value, label, typed: !picked });
    return lead;
  });
  return { chips, rest: rest.replace(/\s+/g, " ").trim() };
}

// A filter that takes one value replaces its earlier chip; list filters add to theirs.
export function addChip(chips: Chip[], chip: Chip): void {
  if (!LISTS.includes(chip.key)) {
    const at = chips.findIndex((c) => c.key === chip.key && !c.scope);
    if (at >= 0) chips.splice(at, 1);
  }
  chips.push(chip);
}

const CLOSED = /(?:^|\s)[A-Za-z]+:"[^"]*"/;

// The closed `key:"value"` filters of the text, as an unchipped chip comes back to be edited; null when it holds none.
export function closedFilters(text: string): { chips: Chip[]; rest: string } | null {
  if (!CLOSED.test(text)) return null;
  const parsed = parseFilters(text);
  return parsed.chips.length > 0 ? parsed : null;
}

export interface Unchipped {
  chip: Chip;
  text: string;
}

// What a user would type to make the chip: the folder's name for a picked path, the value otherwise.
const typedForm = (c: Chip): string => (c.key === "" ? c.value : `${c.key}:${PATH_KEYS.includes(c.key) && !c.typed ? c.label : c.value}`);

// Backspace at the start turns the last chip back into the text that makes it, before what is typed, caret at its end.
export function unchip(chips: Chip[], input: HTMLInputElement): Unchipped | null {
  const chip = chips.pop();
  if (!chip) return null;
  const text = typedForm(chip);
  input.value = text + input.value;
  input.setSelectionRange(text.length, text.length);
  return chip.key === "" ? null : { chip, text };
}

// The text of an unchipped filter left as it was gives its exact chip back, and the rest stays in the input.
export function restoreEdited(edit: Unchipped | null, input: HTMLInputElement): Chip | null {
  if (!edit || !input.value.startsWith(edit.text)) return null;
  const rest = input.value.slice(edit.text.length);
  if (rest !== "" && !/^\s/.test(rest)) return null;
  input.value = rest.trim();
  return edit.chip;
}

export const caretAtStart = (input: HTMLInputElement): boolean => input.selectionStart === 0 && input.selectionEnd === 0;

// A query as the user built it: each filter as `key: value`, then the free words; the raw form is only for the search itself.
export function friendlyQuery(term: string, separator = " · "): string {
  const { chips, rest } = parseFilters(term);
  return [...chips.map((c) => `${c.key}: ${c.label}`), rest.replace(/"/g, "")].filter(Boolean).join(separator);
}
