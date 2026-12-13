// Completions and chips for `key:value` filters on a search input that runs its query elsewhere, as the Advanced Search does.
// A comma, or Enter on an open filter, closes what is typed into a chip without searching; `exclude:` offers the folders inside the `in:` one.
import { suggestSearch, type Suggestion } from "../../services/ipc/api";
import { el } from "../dom";
import { reportError } from "../organisms/bars/status-line";
import { chipQuery, LISTS, renderChips, splitToken, type Chip } from "./search-chips";
import { DATE_KEYS, dateLabel, datePicker, fixedChoices, mainKey } from "./filter-options";
import { createSelectAll } from "../organisms/bars/search-select-all";
import { attachFilterGhost } from "./filter-ghost";
import { addChip, caretAtStart, closedFilters, DB_VALUE_KEYS, restoreEdited, unchip, type Unchipped, parseFilters, PATH_KEYS } from "./filter-parse";


const DELAY_MS = 200;
const TRAILING_COMMA = /,\s*$/;

export function attachFilterSuggest(field: HTMLElement, input: HTMLInputElement, list: HTMLUListElement): { pending(): boolean; query(): string; set(text: string): void; insert(key: string, value: string): void } {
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
    list.querySelectorAll("li[role=option]").forEach((li, i) => li.setAttribute("aria-selected", String(i === active)));
    list.children[active]?.scrollIntoView({ block: "nearest" });
  }

  function choose(picked: string, before: string, s: Suggestion): void {
    const key = mainKey(picked);
    const label = DATE_KEYS.includes(key) ? dateLabel(s.value) : s.label;
    chips.push({ key, value: s.value, label, typed: !PATH_KEYS.includes(key) && !DB_VALUE_KEYS.includes(key) });
    input.value = before;
    close();
    redraw();
    input.focus();
  }

  function show(items: Suggestion[], onPick: (s: Suggestion) => void, extra: HTMLElement[] = []): void {
    found = items;
    pick = onPick;
    list.replaceChildren(
      ...items.map((s) => {
        const li = el("li", { class: "search-hit", role: "option" }, el("span", { class: "hit-name" }, s.label), el("span", { class: "hit-path" }, s.hint));
        li.addEventListener("click", () => pick(s));
        return li;
      }),
      ...extra,
    );
    active = 0;
    list.hidden = false;
    input.setAttribute("aria-expanded", "true");
    mark();
  }

  const query = (): string => [...chips.map(chipQuery), (closingList()?.before ?? input.value).trim()].filter(Boolean).join(" ");
  const selectAll = createSelectAll({
    field,
    input,
    chips,
    query,
    erase: () => {
      chips.length = 0;
      input.value = "";
      close();
      redraw();
    },
  });
  const ghost = attachFilterGhost(field, input, null, () => void suggest());

  async function suggest(): Promise<void> {
    const mine = ++latest;
    const token = splitToken(input.value);
    if (!token) return close();
    try {
      const within = token.key === "exclude" ? chips.find((c) => c.key === "in" && !c.typed)?.value : undefined;
      const hits = fixedChoices(token.key, token.partial) ?? (await suggestSearch(token.key, token.partial, within));
      if (mine !== latest) return;
      const dated = DATE_KEYS.includes(token.key);
      if (hits.length === 0 && !dated) return close();
      lastKey = token.key;
      show(hits, (s) => choose(token.key, token.before, s), dated ? [datePicker((value) => choose(token.key, token.before, { value, label: value, hint: "" }))] : []);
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
    const text = input.value.replace(TRAILING_COMMA, "").trim();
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

  // `exclude:` and `ext:` take several values: a comma after one, or right after its chip, opens the next.
  function commaTyped(): void {
    const text = input.value.replace(TRAILING_COMMA, "");
    const token = splitToken(text);
    const after = token ? token.before.trim() : text.trim();
    const last = chips.at(-1)?.key ?? "";
    const key = token ? token.key : after === "" && LISTS.includes(last) ? last : "";
    const reopen = LISTS.includes(key);
    if (!commitTyped() && !reopen) return;
    if (reopen) {
      input.value = `${after ? `${after} ` : ""}${key}:`;
      void suggest();
    }
  }

  // A filter left empty right after its own chip is the end of a list of values, not a missing one.
  const closingList = (): { before: string } | null => {
    const token = splitToken(input.value);
    return token && !token.partial && chips.at(-1)?.key === token.key ? token : null;
  };

  let editing: Unchipped | null = null;
  function restore(): boolean {
    const chip = restoreEdited(editing, input);
    if (!chip) return false;
    editing = null;
    addChip(chips, chip);
    close();
    redraw();
    return true;
  }

  // A filter that was turned back into text closes into its chip again.
  function rechip(): boolean {
    const parsed = closedFilters(input.value);
    if (!parsed) return false;
    parsed.chips.forEach((c) => addChip(chips, c));
    input.value = parsed.rest;
    close();
    redraw();
    return true;
  }

  input.addEventListener("input", () => {
    window.clearTimeout(timer);
    if (TRAILING_COMMA.test(input.value)) {
      commaTyped();
      return;
    }
    if (/\s$/.test(input.value) && restore()) return;
    if (confirmWithSpace()) return;
    if (/"\s$/.test(input.value) && rechip()) return;
    timer = window.setTimeout(() => void suggest(), DELAY_MS);
  });
  input.addEventListener("keydown", (ev) => {
    if (selectAll.key(ev)) {
      ev.preventDefault();
      ev.stopPropagation();
      return;
    }
    const open = !list.hidden && found.length > 0;
    if (ev.key === "Enter" && restore()) {
      ev.preventDefault();
      ev.stopPropagation();
      return;
    }
    if (ev.key === "ArrowDown" && open) active = (active + 1) % found.length;
    else if (ev.key === "ArrowUp" && open) active = (active - 1 + found.length) % found.length;
    else if ((ev.key === "Enter" || (ev.key === "Tab" && !ev.shiftKey)) && open) {
      const s = found[active];
      if (s) pick(s);
    } else if (ev.key === "Enter" && rechip()) {
      // The closed filter is a chip again; the next Enter searches.
    } else if (ev.key === "Enter" && closingList()) {
      input.value = closingList()?.before.trim() ?? "";
      close();
    } else if (ev.key === "Enter" && splitToken(input.value)) commitTyped();
    else if (ev.key === "Escape" && open) close();
    else if (ev.key === "Backspace" && caretAtStart(input) && chips.length > 0) {
      editing = unchip(chips, input);
      redraw();
      void suggest();
    } else return;
    ev.preventDefault();
    ev.stopPropagation();
    if (!ev.key.startsWith("Arrow")) return;
    ghost.hide();
    mark();
  });
  // Pasted or dropped filters become chips at once, the words go in where the selection was.
  function takeText(ev: Event, text: string): void {
    const { chips: found, rest } = parseFilters(text);
    if (found.length === 0) return;
    ev.preventDefault();
    input.setRangeText(rest, input.selectionStart ?? input.value.length, input.selectionEnd ?? input.value.length, "end");
    found.forEach((c) => addChip(chips, c));
    close();
    redraw();
  }
  input.addEventListener("paste", (ev) => takeText(ev, ev.clipboardData?.getData("text") ?? ""));
  input.addEventListener("drop", (ev) => takeText(ev, ev.dataTransfer?.getData("text") ?? ""));
  // Mousedown on a suggestion would blur the input and close the list before the click lands.
  // The date picker's own controls must take focus, so only the plain rows keep it in the input.
  list.addEventListener("mousedown", (ev) => { if (!(ev.target instanceof HTMLInputElement || ev.target instanceof HTMLSelectElement)) ev.preventDefault(); });
  input.addEventListener("blur", (ev) => { restore(); if (!(ev.relatedTarget instanceof Node && list.contains(ev.relatedTarget))) close(); });
  list.addEventListener("focusout", (ev) => { if (!(ev.relatedTarget instanceof Node && (list.contains(ev.relatedTarget) || ev.relatedTarget === input))) close(); });
  field.addEventListener("click", () => input.focus());

  return {
    // A filter still waiting for its value blocks the search.
    pending: () => splitToken(input.value)?.partial === "" && !closingList(),
    query,
    // Closes a ready-made filter into a chip, as if it had been typed and confirmed.
    insert(key, value) {
      const k = mainKey(key);
      chips.push({ key: k, value, label: DATE_KEYS.includes(k) ? dateLabel(value) : value, typed: true });
      close();
      redraw();
      input.focus();
    },
    // A saved query turns its quoted filters back into chips, leaving the plain words in the input.
    set(text) {
      chips.length = 0;
      const { chips: found, rest } = parseFilters(text);
      chips.push(...found);
      redraw();
      input.value = rest.trim();
      close();
    },
  };
}
