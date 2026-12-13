// Typed-path editing for the navigation bar: turns the breadcrumb into an input and goes to the place it names.
import { consoleNames, listChildren, listFavorites, listReview } from "../../../services/ipc/api";
import { boardCategory, findNode, keyOf, setBoardCategory, state, virtualRoot, type VirtualId } from "../../../services/store/state";
import { isMainCategory, nameWithoutIdentifier } from "../../../services/store/node-info";
import { loadPath } from "../../../services/store/virtual";
import { commandWordOf, goCodeOf, isCommand, resolveGo } from "../../../services/store/go-code";
import { runConsole } from "../../../hooks/console-commands";
import { openInApp } from "../../../hooks/path-actions";
import type { Place } from "../../../services/store/place";
import { clearStatus, setStatus, reportError } from "./status-line";
import { textInput } from "../../atoms/text-input";
import { attachSuggestions, type Target } from "./path-suggest";
import { attachBarSearch } from "./path-search";
import { runSearch } from "../../../hooks/advanced-search";
import type { TreeNode } from "../../../services/ipc/types";

const VIRTUAL_IDS: VirtualId[] = ["favorites", "downloads", "review", "board", "documents", "pictures", "music", "videos", "desktop"];

const cleaned = (text: string): string => text.trim().replace(/^"+|"+$/g, "");
const splitPath = (text: string): string[] => cleaned(text).split(/[\\/]/).filter(Boolean);

export const rootName = (root: string | undefined): string => splitPath(root ?? "").pop() ?? "";

const same = (a: string, b: string) => a.toLowerCase() === b.toLowerCase();

// Canonical names of the typed folders below `level`, loading each one on the way; null when one is missing.
async function walk(level: TreeNode[], typed: string[]): Promise<string[] | null> {
  const found: string[] = [];
  for (const part of typed) {
    const node = level.find((n) => same(n.name, part));
    if (!node) return null;
    found.push(node.name);
    if (node.children === null && node.hasChildren) node.children = await listChildren(node.relParts);
    level = node.children ?? [];
  }
  return found;
}

// `/favorites/<favorite>/...` and `/board` name the virtual root entries, which live in no folder on disk.
async function resolveVirtual(id: VirtualId, rest: string[]): Promise<Place | null> {
  const [name, ...below] = rest;
  // A typed path still reaches a native folder hidden from the lists, as long as the machine has it.
  const native = id !== "downloads" ? virtualRoot(id) : null;
  if (native !== null && !state.systemFound.includes(native)) return null;
  if (id === "board") {
    // `/board/<category>` narrows the board to a main category, typed with or without its id.
    const category = name === undefined ? null : (state.tree?.nodes ?? []).find((n) => isMainCategory(n) && (same(n.name, name) || same(nameWithoutIdentifier(n), name)));
    if (category === undefined || below.length > 0) return null;
    setBoardCategory(category?.name ?? null);
    return { virtual: id, via: null, key: null };
  }
  if (name === undefined) return { virtual: id, via: null, key: null };
  const system = virtualRoot(id);
  if (system !== null) {
    const top = await listChildren([system]);
    state.system[system] = top;
    const found = await walk(top, [name, ...below]);
    return found && { virtual: id, via: keyOf([system, found[0] ?? name]), key: keyOf([system, ...found]) };
  }
  const favorite = (await (id === "review" ? listReview() : listFavorites())).find((p) => same(p.at(-1) ?? "", name));
  if (!favorite) return null;
  await loadPath(favorite);
  const node = findNode(favorite);
  const found = node ? await walk([node], [node.name, ...below]) : null;
  if (found === null) return null;
  return { virtual: id, via: keyOf(favorite), key: keyOf([...favorite.slice(0, -1), ...found]) };
}

// Maps a typed path to an existing place: inside the storage or a virtual entry; undefined when outside the storage.
async function resolveTyped(text: string): Promise<Place | null | undefined> {
  const typed = splitPath(text);
  const id = VIRTUAL_IDS.find((v) => same(v, typed[0] ?? ""));
  if (id && /^[\\/]/.test(cleaned(text))) return resolveVirtual(id, typed.slice(1));
  const root = splitPath(state.tree?.root ?? "");
  if (typed.includes("..") || typed.length < root.length || !root.every((p, i) => same(p, typed[i] ?? ""))) return undefined;
  const found = await walk(state.tree?.nodes ?? [], typed.slice(root.length));
  return found && { virtual: null, via: null, key: found.length > 0 ? keyOf(found) : null };
}

// Inside a virtual entry the typed form is its symbolic path, so Enter comes back to the same place.
function currentPath(root: string): string {
  const parts = state.selectedKey?.split("/") ?? [];
  // The folder the view stands in, not the item selected inside it; views that report none keep the selection.
  if (state.virtual === null) return [root.replace(/[\\/]+$/, ""), ...(typeof state.shownNow === "string" ? (state.shownNow === "" ? [] : state.shownNow.split("/")) : parts)].join("\\");
  const category = state.virtual === "board" ? findNode([boardCategory() ?? ""]) : null;
  if (category) return ["", "BOARD", nameWithoutIdentifier(category)].join("\\");
  const below = state.via === null ? [] : parts.slice(state.via.split("/").length - 1);
  return ["", state.virtual.toUpperCase(), ...below].join("\\");
}

export function createPathInput(path: HTMLElement, render: () => void, visit: (place: Place) => Promise<void>, search: (term: string) => void): { editing(): boolean; start(): void } {
  let editing = false;
  let suggest: ReturnType<typeof attachSuggestions> | null = null;
  let favorites: string[][] = [];
  let detachSearch: (() => void) | null = null;

  function stopEditing(): void {
    editing = false;
    suggest?.destroy();
    suggest = null;
    detachSearch?.();
    detachSearch = null;
    path.classList.remove("editing");
    render();
  }

  function start(): void {
    if (editing || !state.tree) return;
    editing = true;
    path.classList.add("editing");
    const input = textInput({ class: "path-input", "aria-label": "Path" });
    if (state.virtual === "search") return startSearching(input);
    input.value = currentPath(state.tree.root);
    const dropdown = attachSuggestions(input, path, () => favorites, (target) => void openTarget(target, input));
    suggest = dropdown;
    favorites = [];
    listFavorites().then((found) => {
      favorites = found;
      if (editing) dropdown.refresh();
    }).catch((e: unknown) => console.warn("Favorites lookup failed", e));
    input.addEventListener("keydown", (ev) => {
      if (dropdown.key(ev)) return;
      if (ev.key === "Escape") {
        ev.stopPropagation();
        clearStatus();
        stopEditing();
      } else if (ev.key === "Enter") {
        ev.preventDefault();
        void submit(input);
      }
    });
    input.addEventListener("input", () => input.removeAttribute("aria-invalid"));
    input.addEventListener("blur", () => { if (editing) stopEditing(); });
    path.replaceChildren(input);
    input.focus();
    input.select();
  }

  // In the Advanced Search tab the bar takes filters, not paths.
  function startSearching(input: HTMLInputElement): void {
    path.replaceChildren(input);
    detachSearch = attachBarSearch(path, input, (query) => {
      if (!runSearch(query)) return;
      clearStatus();
      stopEditing();
    }, () => {
      clearStatus();
      stopEditing();
    });
    input.addEventListener("blur", (ev) => { if (editing && !(ev.relatedTarget instanceof Node && path.nextElementSibling?.contains(ev.relatedTarget))) stopEditing(); });
    input.focus();
  }

  async function submit(input: HTMLInputElement): Promise<void> {
    if (isCommand(input.value)) return goCodeOf(input.value) !== null ? runGo(input) : runTyped(input);
    let target: Place | null | undefined;
    try {
      target = await resolveTyped(input.value);
    } catch (e) {
      target = null;
      console.warn("Path lookup failed", e);
    }
    if (target === undefined) {
      input.removeAttribute("aria-invalid");
      input.value = currentPath(state.tree?.root ?? "");
      input.select();
      setStatus("error", "You can only browse inside your storage");
      return;
    }
    if (target === null) {
      input.setAttribute("aria-invalid", "true");
      setStatus("error", "That folder does not exist in the storage");
      return;
    }
    await go(target);
  }

  async function go(target: Place): Promise<void> {
    clearStatus();
    editing = false;
    path.classList.remove("editing");
    suggest?.destroy();
    suggest = null;
    try {
      await visit(target);
    } catch (e) {
      reportError("error", e);
    }
    render();
  }

  // A code that stops partway names the missing part and leaves the bar open, rather than landing on a parent.
  async function runGo(input: HTMLInputElement): Promise<void> {
    let found: TreeNode | string;
    try {
      found = await resolveGo(input.value, state.tree?.nodes ?? [], (n) => listChildren(n.relParts));
    } catch (e) {
      reportError("error", e);
      return;
    }
    if (typeof found === "string") {
      input.setAttribute("aria-invalid", "true");
      setStatus("error", found);
      return;
    }
    // Entering, not just selecting: the code names the folder to stand in.
    await openInApp(found);
  }

  // A typed command name runs only when it is one the machine lists, so a stray word never starts anything.
  async function runTyped(input: HTMLInputElement): Promise<void> {
    const word = commandWordOf(input.value);
    let name: string | undefined;
    try {
      name = (await consoleNames()).find((n) => n.toLowerCase() === word.toLowerCase());
    } catch (e) {
      reportError("error", e);
      return;
    }
    if (name === undefined) {
      input.setAttribute("aria-invalid", "true");
      setStatus("error", `Unknown command "${word}". Try "> go 203.w15"`);
      return;
    }
    clearStatus();
    stopEditing();
    await runConsole(name);
  }

  async function openTarget(target: Target, input: HTMLInputElement): Promise<void> {
    if (target.kind === "search") {
      clearStatus();
      stopEditing();
      search(target.term);
      return;
    }
    if (target.kind === "place") return go(target.place);
    if (target.kind === "go") return runGo(input);
    if (target.kind === "console") {
      clearStatus();
      stopEditing();
      return runConsole(target.name);
    }
    try {
      await loadPath(target.path);
    } catch (e) {
      reportError("error", e);
      return;
    }
    await go({ virtual: "favorites", via: keyOf(target.path), key: keyOf(target.path) });
  }

  return { editing: () => editing, start };
}
