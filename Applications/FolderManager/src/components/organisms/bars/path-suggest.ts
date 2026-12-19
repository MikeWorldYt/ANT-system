// Address-bar autocomplete: main nodes, favorites and native folders that match what is typed, then a shortcut to Advanced Search.
import { el } from "../../dom";
import { guiIcon } from "../../atoms/gui-icons";
import { folderIcon } from "../../atoms/icons";
import { hitIcon } from "../../../hooks/search-drag";
import { VIRTUAL_ENTRIES } from "../../molecules/virtual-entry";
import { keyOf, state, virtualRoot, type VirtualId } from "../../../services/store/state";
import { displayNodeName, isMainCategory, nameWithoutIdentifier } from "../../../services/store/node-info";
import type { Place } from "../../../services/store/place";
import { capture, settle } from "../../../services/motion";
import { consoleNames } from "../../../services/ipc/api";
import { commandWordOf, goCodeOf, isCommand, parseCode, resolveLoaded } from "../../../services/store/go-code";

export type Target = { kind: "place"; place: Place } | { kind: "favorite"; path: string[] } | { kind: "search"; term: string } | { kind: "go"; code: string } | { kind: "console"; name: string };

interface Suggestion {
  key: string;
  label: string;
  group: string;
  complete: string;
  icon: Element;
  target: Target;
}

const LIMIT = 8;

// A typed folder path is already being walked, so only a lone name is completed.
const queryOf = (text: string): string => {
  const q = text.trim().replace(/^"+|"+$/g, "").replace(/^[\\/]+/, "").trim();
  return /[\\/]/.test(q) ? "" : q;
};

function build(q: string, favorites: string[][]): Suggestion[] {
  const low = q.toLowerCase();
  const hit = (...names: string[]) => names.some((n) => n.toLowerCase().startsWith(low));
  const root = (state.tree?.root ?? "").replace(/[\\/]+$/, "");
  const nodes: Suggestion[] = (state.tree?.nodes ?? [])
    .filter((n) => isMainCategory(n) && hit(n.name, nameWithoutIdentifier(n)))
    .map((n) => ({ key: `node:${n.name}`, label: n.name, group: "Main nodes", complete: `${root}\\${n.name}`, icon: folderIcon(n), target: { kind: "place", place: { virtual: null, via: null, key: keyOf(n.relParts) } } }));
  // A main node that is also a favorite is already listed above.
  const stars: Suggestion[] = favorites
    .filter((p) => p.length > 1 && hit(p.at(-1) ?? "", (p.at(-1) ?? "").replace(/^[^.]*\./, "")))
    .map((p) => ({ key: `fav:${keyOf(p)}`, label: p.at(-1) ?? "", group: "Favorites", complete: `\\FAVORITES\\${p.at(-1) ?? ""}`, icon: hitIcon(p), target: { kind: "favorite", path: p } }));
  // Hidden from the panel by the settings or not, every native folder the machine has is reachable from the bar.
  const has = (id: VirtualId) => virtualRoot(id) === null || id === "downloads" || state.systemFound.includes(virtualRoot(id) ?? "");
  const native: Suggestion[] = VIRTUAL_ENTRIES
    .filter((e) => !["favorites", "board", "search"].includes(e.id) && has(e.id) && hit(e.label))
    .map((e) => ({ key: `sys:${e.id}`, label: e.label, group: "Native folders", complete: `\\${e.label}`, icon: el("span", { class: "virtual-icon", "aria-hidden": "true" }, guiIcon(e.icon)), target: { kind: "place", place: { virtual: e.id, via: null, key: null } } }));
  // Recordings, Screenshots and Templates are root folders of the storage that the panel lists with the native ones.
  const system: Suggestion[] = (state.tree?.nodes ?? [])
    .filter((n) => !n.file && !n.ghost && !isMainCategory(n) && hit(displayNodeName(n), n.name))
    .map((n) => ({ key: `node:${n.name}`, label: displayNodeName(n), group: "Native folders", complete: `${root}\${n.name}`, icon: folderIcon(n), target: { kind: "place", place: { virtual: null, via: null, key: keyOf(n.relParts) } } }));
  const search: Suggestion = { key: "search", label: `Search for "${q}"`, group: "", complete: "", icon: guiIcon("search"), target: { kind: "search", term: q } };
  return [...nodes, ...stars, ...native, ...system].slice(0, LIMIT).concat(search);
}

const goHint = (): Suggestion => ({ key: "go:hint", label: "go <code>", group: "", complete: "> go ", icon: guiIcon("forward"), target: { kind: "go", code: "" } });

// In ">" mode the list holds the commands: `go`, labelled with the folder when the loaded tree already resolves it, and the terminals and custom commands this machine has.
function commandRows(text: string, names: string[]): Suggestion[] {
  const code = goCodeOf(text);
  if (code) {
    const steps = parseCode(code);
    const found = typeof steps === "string" ? null : resolveLoaded(steps, state.tree?.nodes ?? []);
    const last = found && found.missing === null && found.pending === null ? found.nodes.at(-1) : undefined;
    const label = last && found ? found.nodes.map((n) => n.name).join(" \u203a ") : code;
    return [{ key: "go", label: `Go to ${label}`, group: "", complete: `> go ${code}`, icon: last ? folderIcon(last) : guiIcon("forward"), target: { kind: "go", code } }];
  }
  const word = commandWordOf(text).toLowerCase();
  const rows = names.filter((n) => n.toLowerCase().startsWith(word)).map((n): Suggestion => ({ key: `cmd:${n}`, label: `Open ${n} here`, group: "", complete: `> ${n}`, icon: guiIcon("forward"), target: { kind: "console", name: n } }));
  return "go".startsWith(word) ? [goHint(), ...rows] : rows;
}

export function attachSuggestions(input: HTMLInputElement, anchor: HTMLElement, favorites: () => string[][], open: (target: Target) => void): { key(ev: KeyboardEvent): boolean; refresh(): void; destroy(): void } {
  const list = el("ul", { class: "path-suggest", id: "path-suggest", role: "listbox", "aria-label": "Suggestions" });
  list.hidden = true;
  // Outside the breadcrumb, which scrolls and would clip it.
  anchor.after(list);
  input.setAttribute("role", "combobox");
  input.setAttribute("aria-expanded", "false");
  input.setAttribute("aria-controls", "path-suggest");
  input.setAttribute("aria-haspopup", "listbox");
  input.setAttribute("aria-autocomplete", "list");

  let items: Suggestion[] = [];
  let active = -1;
  let chosen = false;
  let activeKey = "";
  let touched = false;
  let names: string[] = [];

  const isOpen = () => !list.hidden && items.length > 0;

  function close(): void {
    list.hidden = true;
    input.setAttribute("aria-expanded", "false");
    input.removeAttribute("aria-activedescendant");
    items = [];
    chosen = false;
    active = -1;
  }

  function mark(scroll = true): void {
    const options = list.querySelectorAll("li[role=option]");
    options.forEach((li, i) => li.setAttribute("aria-selected", String(chosen && i === active)));
    const current = chosen ? options[active] : undefined;
    activeKey = chosen ? (items[active]?.key ?? "") : "";
    if (current) input.setAttribute("aria-activedescendant", current.id);
    else input.removeAttribute("aria-activedescendant");
    if (scroll) current?.scrollIntoView({ block: "nearest" });
  }

  function pick(i: number): void {
    const target = items[i]?.target;
    if (!target) return;
    if (target.kind === "go" && !target.code) {
      input.value = items[i]?.complete ?? "";
      input.focus();
      return update();
    }
    close();
    open(target);
  }

  function update(): void {
    const q = queryOf(input.value);
    if (!q) return close();
    items = isCommand(input.value) ? commandRows(input.value, names) : build(q, favorites());
    let group = "";
    const rows = items.flatMap((s, i) => {
      const li = el("li", { class: "search-hit", role: "option", id: `path-suggest-${i}` }, s.icon, el("span", { class: "hit-name" }, s.label));
      li.dataset.rk = s.key;
      li.addEventListener("click", () => pick(i));
      // mousemove, not mouseenter: a rebuilt list under a still cursor must not move the highlight.
      li.addEventListener("mousemove", () => {
        if (chosen && active === i) return;
        active = i;
        chosen = true;
        mark(false);
      });
      const lead = s.target.kind === "search" ? (i > 0 ? [el("li", { class: "search-divider", role: "separator" })] : []) : s.group !== group ? [el("li", { class: "suggest-group", role: "presentation" }, s.group)] : [];
      if (s.group !== group && lead[0]) lead[0].dataset.rk = `g:${s.group}`;
      group = s.group;
      return [...lead, li];
    });
    const snap = list.hidden ? null : capture(list);
    const top = list.scrollTop;
    list.replaceChildren(...rows);
    list.style.left = `${anchor.offsetLeft}px`;
    list.style.top = `${anchor.offsetTop + anchor.offsetHeight + 4}px`;
    list.style.width = `${anchor.offsetWidth}px`;
    list.style.setProperty("--avail", `${window.innerHeight - anchor.getBoundingClientRect().bottom - 8}px`);
    list.hidden = false;
    input.setAttribute("aria-expanded", "true");
    // The user's pick is followed by identity, so a refreshed list keeps it where it moved to.
    const kept = chosen ? items.findIndex((s) => s.key === activeKey) : -1;
    chosen = kept >= 0;
    active = kept;
    list.scrollTop = top;
    mark(false);
    settle(list, snap);
  }

  consoleNames().then((found) => {
    names = found;
    if (touched) update();
  }).catch((e: unknown) => console.warn("Command lookup failed", e));

  input.addEventListener("input", () => {
    touched = true;
    update();
  });

  function key(ev: KeyboardEvent): boolean {
    const handled = (): true => {
      ev.preventDefault();
      ev.stopPropagation();
      return true;
    };
    if (ev.key === "ArrowDown" && !isOpen() && queryOf(input.value)) {
      update();
      return handled();
    }
    if ((ev.key === "ArrowDown" || ev.key === "ArrowUp") && isOpen()) {
      const step = ev.key === "ArrowDown" ? 1 : -1;
      active = chosen ? (active + step + items.length) % items.length : step === 1 ? 0 : items.length - 1;
      chosen = true;
      mark();
      return handled();
    }
    if (ev.key === "Enter" && isOpen() && chosen) {
      pick(active);
      return handled();
    }
    if (ev.key === "Tab" && !ev.shiftKey && isOpen()) {
      const completion = items[chosen ? active : 0];
      if (!completion || completion.target.kind === "search") return false;
      input.value = completion.complete;
      update();
      return handled();
    }
    if (ev.key === "Escape" && isOpen()) {
      close();
      return handled();
    }
    return false;
  }

  return { key, refresh: () => touched && update(), destroy: () => list.remove() };
}
