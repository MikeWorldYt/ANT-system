// Search box of the navigation bar: filter chips, completions for `key:` and a results list.
import { searchDisk, searchFiles, searchNodes, suggestSearch, type FileHit, type Suggestion } from "../../../services/ipc/api";
import { el } from "../../dom";
import { guiIcon } from "../../atoms/gui-icons";
import { findNode, reveal } from "../../../services/store/state";
import { setStatus, reportError } from "./status-line";
import { addChip, caretAtStart, closedFilters, parseFilters, restoreEdited, unchip, type Unchipped } from "../../molecules/filter-parse";
import { createSelectAll } from "./search-select-all";
import { createSearchStrip } from "./search-strip";
import { chipQuery, renderChips, splitToken, type Chip } from "../../molecules/search-chips";
import { attachFilterGhost } from "../../molecules/filter-ghost";
import { mainKey } from "../../molecules/filter-options";
import { plural } from "../../../services/plural";
import { capture, settle } from "../../../services/motion";
import { textInput } from "../../atoms/text-input";
import { hitIcon, installSearchDrag } from "../../../hooks/search-drag";
import { clearFilter } from "../../../services/store/scope-filter";
import { createSearchScope } from "./search-scope";

interface Item {
  key: string;
  label: string;
  hint: string;
  parts?: string[];
  icon?: HTMLElement;
  pick(): void;
}

export type SearchMode = "folders" | "files";

const MODES: Record<SearchMode, { placeholder: string; label: string }> = {
  folders: { placeholder: "Search", label: "Search folders" },
  files: { placeholder: "Search files", label: "Search files inside folders" },
};

const LIMIT = 50;
const DELAY_MS = 200;
// Walking the whole storage can be heavy, so it waits until typing has been idle this long.
const REST_DELAY_MS = 1_300;

export function createSearchBar(openAdvanced: (term: string) => void): { element: HTMLElement; follow(): void; focus(mode: SearchMode): void } {
  const input = textInput({
    class: "search-input",
    placeholder: "Search",
    "aria-label": "Search folders",
    title: "Use filters in: exclude: name: depth: status: owner:",
    role: "combobox",
    "aria-expanded": "false",
    "aria-controls": "search-results",
    "aria-haspopup": "listbox",
    "aria-autocomplete": "list",
  });
  const icon = el("button", { type: "button", class: "search-advanced", "aria-label": "Open Advanced Search", title: "Advanced Search" }, guiIcon("search"));
  // Chips and text share one strip, so both scroll left together as the query grows while the magnifier stays put.
  const field = el("div", { class: "search-field" }, createSearchStrip(input), icon);
  // The bar searches folders, so it completes only the filters that narrow folders.
  const ghost = attachFilterGhost(field, input, ["in", "from", "exclude", "name", "depth", "status", "owner", "client", "holder", "tag"], () => void run());
  const list = el("ul", { class: "search-results", id: "search-results", role: "listbox", "aria-label": "Search results" });
  list.hidden = true;
  const live = el("div", { role: "status", "aria-live": "polite" });
  // Screen-reader-only: the visible messages sit in the list, outside the option set.
  Object.assign(live.style, { position: "absolute", width: "1px", height: "1px", overflow: "hidden", clip: "rect(0 0 0 0)", whiteSpace: "nowrap" });
  const element = el("div", { class: "search-box collapsed" }, field, list, live);

  const chips: Chip[] = [];
  let mode: SearchMode = "folders";
  let focused = false;
  // Database matches come first in hits, then the rest of the storage from the slow pass.
  let hits: string[][] = [];
  let dbCount = 0;
  let restPending = false;
  let items: Item[] = [];
  // Indexes where a divider goes: before the slow-pass items and before the support folders.
  let dividers: number[] = [];
  let lastSuggest: { key: string; prefix: string; found: Suggestion[] } | null = null;
  // -1 while a filter completion is offered, so Enter has one meaning at a time.
  let active = 0;
  // Streaming batches rebuild the list, so a user's pick is followed by key and not by index.
  let chosen = false;
  // Filter completions are listed in place of results, and Enter takes the first of them.
  let suggesting = false;
  let activeKey = "";
  let latest = 0;
  let timer: number | undefined;
  let restTimer: number | undefined;
  // The running disk walk; aborting it tells the backend to stop reading folders.
  let walk: AbortController | undefined;
  let renderQueued = false;

  function endWalk(): void {
    walk?.abort();
    walk = undefined;
  }

  // Hits can land many per frame, so the list is rebuilt at most once per frame.
  function renderSoon(): void {
    if (renderQueued) return;
    renderQueued = true;
    requestAnimationFrame(() => {
      renderQueued = false;
      if (restPending) renderHits();
    });
  }

  // The input stays focusable while collapsed so Tab and Ctrl+F reach it and expand the box.
  const sync = () => {
    const collapsed = element.classList.toggle("collapsed", !focused && input.value === "" && chips.length === 0);
    // Collapsed, the button is only the box's face, so Tab stops once, on the input.
    icon.tabIndex = collapsed ? -1 : 0;
  };
  const redraw = () => {
    renderChips(field, input, chips, () => {
      sync();
      void run();
    });
    sync();
  };
  const scope = createSearchScope(chips, input, redraw);
  const selectAll = createSelectAll({
    field,
    input,
    chips,
    query: () => queryText(),
    erase: () => {
      window.clearTimeout(timer);
      latest++;
      if (scope.has()) scope.drop();
      chips.length = 0;
      input.value = "";
      ghost.hide();
      redraw();
      close();
    },
  });

  function close(): void {
    window.clearTimeout(restTimer);
    endWalk();
    list.hidden = true;
    input.setAttribute("aria-expanded", "false");
    input.removeAttribute("aria-activedescendant");
    live.textContent = "";
  }

  function mark(scroll = true): void {
    const options = list.querySelectorAll("li[role=option]");
    options.forEach((li, i) => li.setAttribute("aria-selected", String(i === active)));
    const current = options[active];
    activeKey = items[active]?.key ?? "";
    if (current) input.setAttribute("aria-activedescendant", current.id);
    else input.removeAttribute("aria-activedescendant");
    if (chosen) ghost.hide();
    if (!scroll) return;
    if (current) current.scrollIntoView({ block: "nearest" });
    else list.scrollTop = 0;
  }

  // Stops a running search for good: late hits are dropped and the list stays shut until the user comes back.
  function pause(): void {
    latest++;
    window.clearTimeout(timer);
    restPending = false;
    close();
  }

  function show(extra: string[] = []): void {
    const rows = items.flatMap((item, i) => {
      const icon = item.icon ? [item.icon] : item.parts ? [hitIcon(item.parts)] : [];
      const li = el("li", { class: "search-hit", role: "option", id: `search-hit-${i}` }, ...icon, el("span", { class: "hit-name" }, item.label), el("span", { class: "hit-path" }, item.hint));
      if (item.parts) li.dataset.key = item.parts.join("/");
      li.dataset.rk = item.key;
      li.addEventListener("click", item.pick);
      // mousemove, not mouseenter: a rebuilt list under a still cursor must not move the highlight.
      li.addEventListener("mousemove", () => {
        if (active === i) return;
        active = i;
        chosen = true;
        mark(false);
      });
      return dividers.includes(i) ? [el("li", { class: "search-divider", role: "separator" }), li] : [li];
    });
    const notes = items.length === 0 ? ["No matches", ...extra] : extra;
    rows.push(...notes.map((text) => {
      const note = el("li", { class: "search-empty", role: "presentation" }, text);
      note.dataset.rk = `n:${text}`;
      return note;
    }));
    const snap = list.hidden ? null : capture(list);
    const top = list.scrollTop;
    list.replaceChildren(...rows);
    live.textContent = items.length === 0 ? "No matches" : plural(items.length, "result");
    const wasHidden = list.hidden === true;
    list.hidden = false;
    input.setAttribute("aria-expanded", "true");
    const kept = chosen ? items.findIndex((item) => item.key === activeKey) : -1;
    active = kept >= 0 ? kept : ghost.pending() ? -1 : 0;
    if (kept < 0) chosen = false;
    if (!wasHidden) list.scrollTop = top;
    mark(wasHidden || kept < 0);
    settle(list, snap);
  }

  function pickSuggestion(picked: string, before: string, s: Suggestion): void {
    const key = mainKey(picked);
    chips.push({ key, value: s.value, label: s.label });
    input.value = before;
    lastSuggest = null;
    redraw();
    input.focus();
    void run();
  }

  function setMode(next: SearchMode): void {
    mode = next;
    input.placeholder = MODES[next].placeholder;
    input.setAttribute("aria-label", MODES[next].label);
    element.classList.toggle("files-mode", next === "files");
  }

  const queryText = (): string => [...chips.map(chipQuery), input.value.trim()].filter(Boolean).join(" ");

  async function suggest(key: string, before: string, partial: string, mine: number): Promise<boolean> {
    const found = await suggestSearch(key, partial);
    if (mine !== latest) return true;
    lastSuggest = { key, prefix: partial, found };
    if (found.length === 0) return false;
    items = found.map((s) => ({ key: `${s.value}|${s.label}`, label: s.label, hint: s.hint, pick: () => pickSuggestion(key, before, s) }));
    // Folder suggestions list the support folders last; the divider sets them apart from the nodes.
    const support = key === "in" ? found.findIndex((s) => isSupport(s.value.split("/"))) : -1;
    dividers = support > 0 ? [support] : [];
    suggesting = true;
    show();
    return true;
  }

  const isSupport = (parts: string[]): boolean => parts.some((p) => /^(REV|RES|TPL|SS|REC)\./i.test(p));

  // Database matches first, then the rest of the storage below a divider, each capped at LIMIT.
  function renderHits(): void {
    const dbShown = Math.min(dbCount, LIMIT);
    const restShown = Math.min(hits.length - dbCount, LIMIT);
    const shown = hits.map((_, at) => at).filter((at) => at < dbShown || (at >= dbCount && at < dbCount + restShown));
    // Support folders and what sits in them go last, so the nodes the user looks for come first.
    const [plain, support] = [shown.filter((at) => !isSupport(hits[at] ?? [])), shown.filter((at) => isSupport(hits[at] ?? []))];
    const picks = [...plain, ...support];
    items = picks.map((at) => {
      const parts = hits[at] ?? [];
      return { key: parts.join("/"), label: parts[parts.length - 1] ?? "", hint: parts.slice(0, -1).join(" › "), parts, pick: () => void open(at) };
    });
    const notes: string[] = [];
    if (dbCount > LIMIT) notes.push(`${dbCount - LIMIT} more, narrow the search`);
    if (restPending) notes.push("Searching the rest of the storage…");
    const plainDb = plain.filter((at) => at < dbCount).length;
    dividers = [plainDb > 0 && plainDb < plain.length ? plainDb : -1, plain.length > 0 && support.length > 0 ? plain.length : -1].filter((at) => at > 0);
    show(notes);
  }

  async function runFiles(mine: number): Promise<void> {
    endWalk();
    walk = new AbortController();
    const found = await searchFiles(queryText(), walk.signal);
    if (mine !== latest) return;
    items = found.slice(0, LIMIT).map((hit: FileHit) => ({
      key: [...hit.folder, hit.name].join("/"),
      label: hit.name,
      hint: hit.folder.join(" › "),
      icon: hitIcon(hit.folder),
      pick: () => void openFile(hit),
    }));
    dividers = [];
    show(found.length > LIMIT ? [`${found.length - LIMIT} more, narrow the search`] : []);
  }

  async function searchRest(): Promise<void> {
    if (!focused || list.hidden) return;
    const mine = latest;
    restPending = true;
    renderHits();
    endWalk();
    const signal = (walk = new AbortController()).signal;
    const known = new Set(hits.slice(0, dbCount).map((parts) => parts.join("/")));
    hits = hits.slice(0, dbCount);
    // Each folder shows as soon as the walk finds it; a newer query makes late ones drop.
    const onHit = (parts: string[]): void => {
      const key = parts.join("/");
      if (mine !== latest || known.has(key)) return;
      known.add(key);
      hits.push(parts);
      renderSoon();
    };
    try {
      await searchDisk(queryText(), onHit, signal);
    } catch (e) {
      if (mine === latest) reportError("error", e);
    }
    if (mine !== latest) return;
    restPending = false;
    if (!signal.aborted) renderHits();
  }

  async function run(): Promise<void> {
    const mine = ++latest;
    window.clearTimeout(restTimer);
    endWalk();
    restPending = false;
    chosen = false;
    suggesting = false;
    if (scope.update()) {
      // A filter key being typed still offers its values while the folder is filtered.
      const typing = splitToken(input.value);
      if (!(typing && (await suggest(typing.key, typing.before, typing.partial, mine)))) close();
      return;
    }
    const text = input.value.trim();
    if (!text && chips.length === 0) {
      close();
      return;
    }
    try {
      const token = splitToken(input.value);
      if (token && (await suggest(token.key, token.before, token.partial, mine))) return;
      // A filter with no value yet waits for one instead of searching without it.
      if (token && !token.partial) return close();
      if (mode === "files") return await runFiles(mine);
      const found = await searchNodes(queryText());
      if (mine !== latest) return;
      hits = found;
      dbCount = found.length;
      renderHits();
      restTimer = window.setTimeout(() => void searchRest(), REST_DELAY_MS);
    } catch (e) {
      if (mine !== latest) return;
      close();
      reportError("error", e);
    }
  }

  async function open(i: number): Promise<void> {
    const parts = hits[i];
    if (!parts) return;
    pause();
    try {
      await reveal(parts);
    } catch (e) {
      reportError("error", e);
      return;
    }
    if (!findNode(parts)) setStatus("warning", "That folder is no longer there. Refresh and search again");
  }

  // The views list folders only, so a file is shown by selecting the folder that holds it.
  async function openFile(hit: FileHit): Promise<void> {
    pause();
    try {
      await reveal(hit.folder);
    } catch (e) {
      reportError("error", e);
      return;
    }
    if (!findNode(hit.folder)) setStatus("warning", "That folder is no longer there. Refresh and search again");
    else setStatus("info", `"${hit.name}" is in ${hit.folder[hit.folder.length - 1] ?? "the storage"}`);
  }

  // Typing a space right after a complete `key:value` closes it into a chip, as long as a suggestion matches it exactly.
  function confirmWithSpace(): boolean {
    if (!/\s$/.test(input.value) || !lastSuggest) return false;
    const token = splitToken(input.value.trimEnd());
    if (!token || token.key !== lastSuggest.key) return false;
    const exact = lastSuggest.found.find((s) => [s.label, s.value].some((v) => v.toLowerCase() === token.partial.toLowerCase()));
    if (!exact) return false;
    pickSuggestion(token.key, token.before, exact);
    return true;
  }

  // Pasted or dropped filters become chips at once, the words go in where the selection was; a pasted `in:` retargets the scope chip.
  function takeText(ev: Event, text: string): void {
    const { chips: found, rest } = parseFilters(text);
    if (found.length === 0) return;
    ev.preventDefault();
    if (selectAll.active()) selectAll.erase();
    input.setRangeText(rest, input.selectionStart ?? input.value.length, input.selectionEnd ?? input.value.length, "end");
    applyChips(found);
  }
  // The scope chip that was turned into text comes back as the scope while its folder exists.
  let wasScope = false;
  let editing: Unchipped | null = null;
  // Text left as it was typed from a chip gives that chip back, the scope chip re-arming the folder filter.
  function restore(): boolean {
    const chip = restoreEdited(editing, input);
    if (!chip) return false;
    editing = null;
    wasScope = false;
    if (!(chip.scope && scope.adopt(chip.value))) addChip(chips, { ...chip, scope: false });
    redraw();
    scope.typed();
    window.clearTimeout(timer);
    timer = window.setTimeout(() => void run(), DELAY_MS);
    return true;
  }
  function applyChips(found: Chip[]): void {
    for (const c of found) {
      const folder = c.key === "in" && !c.typed;
      if (folder && (scope.retarget(c.value) || (wasScope && scope.adopt(c.value)))) wasScope = false;
      else addChip(chips, c);
    }
    redraw();
    scope.typed();
    window.clearTimeout(timer);
    timer = window.setTimeout(() => void run(), DELAY_MS);
  }
  // A filter turned back into text closes into its chip again.
  function rechip(): boolean {
    const parsed = closedFilters(input.value);
    if (!parsed) return false;
    input.value = parsed.rest;
    applyChips(parsed.chips);
    return true;
  }
  input.addEventListener("paste", (ev) => takeText(ev, ev.clipboardData?.getData("text") ?? ""));
  input.addEventListener("drop", (ev) => takeText(ev, ev.dataTransfer?.getData("text") ?? ""));

  input.addEventListener("input", () => {
    window.clearTimeout(timer);
    if (confirmWithSpace() || (/\s$/.test(input.value) && restore()) || (/"\s$/.test(input.value) && rechip())) return;
    scope.typed();
    if (ghost.pending()) {
      active = -1;
      chosen = false;
      mark(false);
    }
    timer = window.setTimeout(() => void run(), DELAY_MS);
  });
  input.addEventListener("keydown", (ev) => {
    if (selectAll.key(ev)) {
      ev.preventDefault();
      ev.stopPropagation();
      return;
    }
    // Ctrl and Alt combos must reach the global shortcuts, so Ctrl+F and Alt+Left work from inside the box.
    if (!ev.ctrlKey && !ev.metaKey && !ev.altKey) ev.stopPropagation();
    const isOpen = !list.hidden && items.length > 0;
    if (ev.key === "ArrowDown" && list.hidden && (input.value.trim() || chips.length > 0)) void run();
    else if (ev.key === "ArrowDown" && isOpen) {
      active = (active + 1) % items.length;
      chosen = true;
    } else if (ev.key === "ArrowUp" && isOpen && active <= 0) {
      // Up past the first hit goes back to the box instead of wrapping to the bottom.
      chosen = false;
      close();
      ghost.update();
    } else if (ev.key === "ArrowUp" && isOpen) {
      active -= 1;
      chosen = true;
    } else if (ev.key === "Enter") {
      window.clearTimeout(timer);
      if (restore() || rechip()) return ev.preventDefault();
      const hasQuery = input.value.trim() !== "" || chips.some((c) => !c.scope);
      // Enter without a chosen result is a search of its own, which the Advanced Search tab answers better than the quick list.
      if (ev.key === "Enter" && hasQuery && !suggesting && !(isOpen && chosen)) goAdvanced();
      else if (isOpen) items[active]?.pick();
      else void run();
    } else if (ev.key === "Escape") {
      if (scope.has()) scope.drop();
      else if (list.hidden) input.value = "";
      close();
    } else if (ev.key === "Backspace" && caretAtStart(input) && chips.length > 0) {
      wasScope = chips.at(-1)?.scope === true;
      editing = unchip(chips, input);
      redraw();
      scope.typed();
      void run();
    } else return;
    ev.preventDefault();
    if (ev.key.startsWith("Arrow") && chosen) mark();
  });
  // The box stays focused after a pick, so a click is how the user comes back to the paused search.
  input.addEventListener("click", () => { if (list.hidden && (input.value.trim() || chips.length > 0)) void run(); });
  input.addEventListener("focus", () => {
    focused = true;
    scope.arm();
    sync();
    // Data may have changed while the box was closed, so the query runs again instead of showing old hits.
    if (list.hidden && (input.value.trim() || chips.length > 0)) void run();
  });
  installSearchDrag(list, close);
  // Mousedown on a hit would blur the input first and close the list before the click lands.
  list.addEventListener("mousedown", (ev) => ev.preventDefault());
  input.addEventListener("blur", (ev) => {
    // Switching to another window keeps the hits and the storage walk; focus comes back to the box with the window.
    if (!document.hasFocus()) return;
    // Tab onto the Advanced Search button keeps the box open, so that button is a step of its own and not the collapsed box again.
    if (ev.relatedTarget === icon) {
      close();
      return;
    }
    focused = false;
    restore();
    close();
    scope.leave();
    if (input.value === "" && chips.length === 0) setMode("folders");
    sync();
  });
  icon.addEventListener("blur", (ev) => {
    if (ev.relatedTarget === input || !focused) return;
    focused = false;
    close();
    scope.leave();
    if (input.value === "" && chips.length === 0) setMode("folders");
    sync();
  });
  // Keeping focus stops an empty bar from collapsing on press, which swallowed the click below.
  icon.addEventListener("mousedown", (ev) => { if (focused) ev.preventDefault(); });
  // The Advanced Search tab gets what is typed, and it searches files too.
  function goAdvanced(): void {
    const term = queryText();
    window.clearTimeout(timer);
    window.clearTimeout(restTimer);
    latest++;
    input.value = "";
    ghost.hide();
    chips.length = 0;
    clearFilter(true);
    redraw();
    close();
    openAdvanced(term);
  }
  icon.addEventListener("click", (ev) => {
    if (element.classList.contains("collapsed")) return;
    ev.stopPropagation();
    goAdvanced();
  });
  field.addEventListener("click", () => { if (element.classList.contains("collapsed")) input.focus(); });

  return {
    element,
    follow: scope.follow,
    focus(next) {
      const rerun = focused && next !== mode;
      setMode(next);
      input.focus();
      input.select();
      // Already focused means no focus event, so a changed mode searches again here.
      if (rerun && (input.value.trim() || chips.length > 0)) void run();
    },
  };
}
