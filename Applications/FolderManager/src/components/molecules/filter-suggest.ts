// Completions and chips for `key:value` filters on a search input that runs its query elsewhere, as the Advanced Search does.
// A comma, or Enter on an open filter, closes what is typed into a chip without searching; `exclude:` offers the folders inside the `in:` one.
import { suggestSearch, type Suggestion } from "../../services/ipc/api";
import { el } from "../dom";
import { reportError } from "../organisms/bars/status-line";
import { chipQuery, renderChips, splitToken, type Chip } from "./search-chips";

const DELAY_MS = 200;

export function attachFilterSuggest(field: HTMLElement, input: HTMLInputElement, list: HTMLUListElement): { pending(): boolean; query(): string; set(text: string): void } {
  const chips: Chip[] = [];
  let found: Suggestion[] = [];
  let pick: (s: Suggestion) => void = () => undefined;
  let lastKey = "";
  let active = 0;
  let latest = 0;
  let timer: number | undefined;
  list.hidden = true;

  const redraw = () => renderChips(field, input, chips, () => input.focus());

  function close(): void {
    list.hidden = true;
    found = [];
    input.setAttribute("aria-expanded", "false");
  }

  function mark(): void {
    list.querySelectorAll("li").forEach((li, i) => li.setAttribute("aria-selected", String(i === active)));
    list.children[active]?.scrollIntoView({ block: "nearest" });
  }

  function choose(key: string, before: string, s: Suggestion): void {
    chips.push({ key, value: s.value, label: s.label });
    input.value = before;
    close();
    redraw();
    input.focus();
  }

  async function suggest(): Promise<void> {
    const mine = ++latest;
    const token = splitToken(input.value);
    if (!token) return close();
    try {
      const within = token.key === "exclude" ? chips.find((c) => c.key === "in" && !c.typed)?.value : undefined;
      const hits = await suggestSearch(token.key, token.partial, within);
      if (mine !== latest) return;
      if (hits.length === 0) return close();
      found = hits;
      lastKey = token.key;
      pick = (s) => choose(token.key, token.before, s);
      list.replaceChildren(
        ...hits.map((s) => {
          const li = el("li", { class: "search-hit", role: "option" }, el("span", { class: "hit-name" }, s.label), el("span", { class: "hit-path" }, s.hint));
          li.addEventListener("click", () => pick(s));
          return li;
        }),
      );
      active = 0;
      list.hidden = false;
      input.setAttribute("aria-expanded", "true");
      mark();
    } catch (e) {
      if (mine === latest) reportError("error", e, "Search filters");
    }
  }

  // A space right after a value that a suggestion names exactly closes it into a chip.
  function confirmWithSpace(): boolean {
    if (!/\s$/.test(input.value) || found.length === 0) return false;
    const token = splitToken(input.value.trimEnd());
    if (!token || token.key !== lastKey) return false;
    const exact = found.find((s) => [s.label, s.value].some((v) => v.toLowerCase() === token.partial.toLowerCase()));
    if (!exact) return false;
    choose(token.key, token.before, exact);
    return true;
  }

  // Closes the typed filter or words into a chip as they are; returns false when nothing is typed.
  function commitTyped(): boolean {
    const text = input.value.replace(/,\s*$/, "").trim();
    if (!text) return false;
    const token = splitToken(text);
    const key = token?.key ?? "";
    const value = token ? token.partial : text;
    if (!value) return false;
    chips.push({ key, value, label: value, typed: true });
    input.value = token ? token.before.trim() : "";
    close();
    redraw();
    return true;
  }

  input.addEventListener("input", () => {
    window.clearTimeout(timer);
    if (/,\s*$/.test(input.value)) {
      commitTyped();
      return;
    }
    if (confirmWithSpace()) return;
    timer = window.setTimeout(() => void suggest(), DELAY_MS);
  });
  input.addEventListener("keydown", (ev) => {
    const open = !list.hidden && found.length > 0;
    if (ev.key === "ArrowDown" && open) active = (active + 1) % found.length;
    else if (ev.key === "ArrowUp" && open) active = (active - 1 + found.length) % found.length;
    else if ((ev.key === "Enter" || (ev.key === "Tab" && !ev.shiftKey)) && open) {
      const s = found[active];
      if (s) pick(s);
    } else if (ev.key === "Enter" && splitToken(input.value)) commitTyped();
    else if (ev.key === "Escape" && open) close();
    else if (ev.key === "Backspace" && input.value === "" && chips.length > 0) {
      chips.pop();
      redraw();
    } else return;
    ev.preventDefault();
    ev.stopPropagation();
    if (ev.key.startsWith("Arrow")) mark();
  });
  // Mousedown on a suggestion would blur the input and close the list before the click lands.
  list.addEventListener("mousedown", (ev) => ev.preventDefault());
  input.addEventListener("blur", close);
  field.addEventListener("click", () => input.focus());

  return {
    // A filter still waiting for its value blocks the search.
    pending: () => splitToken(input.value)?.partial === "",
    query: () => [...chips.map(chipQuery), input.value.trim()].filter(Boolean).join(" "),
    // A saved query turns its quoted filters back into chips, leaving the plain words in the input.
    set(text) {
      chips.length = 0;
      const rest = text.replace(/(?:^|\s)([A-Za-z]+):"([^"]*)"/g, (_, key: string, raw: string) => {
        const k = key.toLowerCase();
        const picked = k === "in" || k === "exclude" ? raw.startsWith("/") : raw.startsWith("=");
        const value = picked ? raw.slice(1) : raw;
        chips.push({ key: k, value, label: k === "in" || k === "exclude" ? (value.split("/").pop() ?? value) : value, typed: !picked });
        return " ";
      });
      redraw();
      input.value = rest.trim();
      close();
    },
  };
}
