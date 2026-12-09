// The Advanced Search cheat sheet: what each filter does, with examples that drop straight into the box.
import { suggestSearch } from "../../services/ipc/api";
import { el } from "../dom";
import { ALIASES, FILTERS, SAMPLED_KEYS, filterExamples } from "./filter-options";

const aliasesOf = (key: string): string[] => Object.entries(ALIASES).filter(([, main]) => main === key).map(([alias]) => `${alias}:`);
const LETTERS = "abcdefghijklmnoprstw";
const SAMPLE = 2;

// A random first letter makes the capped, ordered suggestions differ each time; an empty prefix is the fallback.
async function sampled(key: string, within: string | undefined): Promise<string[]> {
  const letter = LETTERS[Math.floor(Math.random() * LETTERS.length)] ?? "a";
  for (const prefix of [letter, ""]) {
    const found = await suggestSearch(key, prefix, within);
    // `in:` is typed by folder name, so the chip matches as a term.
    const values = [...new Set(found.map((s) => (key === "in" ? s.label : s.value)))].filter(Boolean);
    if (values.length > 0) return values.sort(() => Math.random() - 0.5).slice(0, SAMPLE);
  }
  return [];
}

export function createFilterHelp(onPick: (key: string, value: string) => void, scope: () => string | undefined): { element: HTMLElement; refresh(): void } {
  const rows = new Map<string, HTMLElement>();
  const cards = FILTERS.filter(([key]) => !Object.hasOwn(ALIASES, key)).map(([key, hint]) => {
    const also = aliasesOf(key);
    const box = el("span", { class: "filter-help-examples" });
    rows.set(key, box);
    return el("li", { class: "filter-help-card" }, el("span", { class: "filter-help-key" }, [`${key}:`, ...also].join(" ")), el("span", { class: "filter-help-hint" }, hint), box);
  });
  const element = el(
    "div",
    { class: "filter-help", "aria-label": "Search filters" },
    el("ul", { class: "filter-help-grid" }, ...cards),
    el("p", { class: "filter-help-tips" }, 'Combine filters freely. Plain words match names; "quotes" match exactly. Dates take ranges like 2025-01-01..2025-12-31.'),
  );

  function fill(key: string, values: string[]): void {
    const buttons = values.map((value) => {
      const b = el("button", { type: "button", class: "filter-help-example", title: `Add ${key}:${value}` }, `${key}: ${value}`);
      b.addEventListener("click", () => onPick(key, value));
      return b;
    });
    rows.get(key)?.replaceChildren(...buttons);
  }

  let latest = 0;
  function refresh(): void {
    const mine = ++latest;
    const fixed = filterExamples();
    rows.forEach((_, key) => fill(key, fixed[key] ?? []));
    const within = scope();
    for (const key of SAMPLED_KEYS) {
      sampled(key, key === "in" ? within : undefined)
        .then((values) => {
          if (mine === latest && values.length > 0) fill(key, values);
        })
        .catch((e: unknown) => console.warn("Filter examples lookup failed", e));
    }
  }

  return { element, refresh };
}
