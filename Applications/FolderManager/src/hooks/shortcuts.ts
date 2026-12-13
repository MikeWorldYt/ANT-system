// Every global keyboard shortcut in one table, so adding or changing one never means hunting through the views.
import { undoLast } from "./undo";
import { activeColumnKey, actedNodes, findNode, keyOf, listed, selectedNode, selectKeys, state, virtualRoot, type KeyCombo } from "../services/store/state";
import { virtualNodes } from "../services/store/virtual";
import { isSystemRoot } from "../services/store/system-folders";
import type { TreeNode } from "../services/ipc/types";
import { deleteActed, favoriteActed } from "./acted-nodes";
import { addNext } from "./ops";
import { openBatchHere } from "./automations/batch-open";
import { pasteHere } from "./paste-target";
import { putOnClipboard } from "./folder-share";
import { openSplit } from "./split";
import { duplicateTab, standingInSelection } from "./tabs";

export interface ShortcutTargets {
  focusSearch(): void;
  searchFiles(): void;
  editPath(): void;
  openSettings(): void;
  goUp(): void;
  openSelected(): void;
  toggleSidePanel(): void;
  toggleNavPane(): void;
  editDetails(): void;
  newTab(): void;
  closeTab(): void;
  nextTab(): void;
  pickView(index: number): void;
}

interface Binding extends KeyCombo {
  // Plain keys act only on the folder views, never while typing in a field or pressing a button.
  plain: boolean;
  // False keeps the native behaviour of the combo inside text fields.
  inFields: boolean;
  run(): void;
}

// Ctrl, or Cmd on macOS and Super elsewhere, whichever the platform reports as meta.
export const EDITABLE_SHORTCUTS: { id: string; label: string; combo: KeyCombo }[] = [
  { id: "focusSearch", label: "Search in Storage", combo: { code: "KeyF", mod: true, alt: false } },
  { id: "searchFiles", label: "Search files in Storage", combo: { code: "KeyK", mod: true, alt: false } },
  { id: "editPath", label: "Edit path", combo: { code: "KeyL", mod: true, alt: false } },
  { id: "newNode", label: "New node", combo: { code: "KeyN", mod: true, alt: false } },
  { id: "newWorknode", label: "New Worknode", combo: { code: "KeyN", mod: true, alt: true } },
  { id: "openSettings", label: "Open Settings", combo: { code: "Comma", mod: true, alt: false } },
  { id: "goUp", label: "Go up one level", combo: { code: "ArrowUp", mod: false, alt: true } },
  { id: "toggleSidePanel", label: "Collapse/Expand side panel", combo: { code: "ArrowRight", mod: true, alt: false } },
  { id: "toggleNavPane", label: "Show/Hide navigation pane", combo: { code: "ArrowLeft", mod: true, alt: false } },
  { id: "toggleFavorite", label: "Add/remove to favorite", combo: { code: "KeyD", mod: true, alt: false } },
  { id: "editDetails", label: "Edit details", combo: { code: "KeyE", mod: true, alt: false } },
  { id: "splitTab", label: "Split tab", combo: { code: "KeyS", mod: true, alt: true } },
  { id: "duplicateTab", label: "Duplicate tab", combo: { code: "KeyD", mod: true, alt: true } },
  // Last, so a combo the user already gave to another action keeps working.
  { id: "openBatch", label: "Open Batch mode", combo: { code: "KeyB", mod: true, alt: false } },
];

const NOT_IN_FIELDS = new Set(["toggleSidePanel", "toggleNavPane", "toggleFavorite", "editDetails", "openBatch"]);

// The folder views own these keys, so the settings page never offers them.
const FIXED_SHORTCUTS: KeyCombo[] = [
  { code: "Delete", mod: false, alt: false },
  { code: "Enter", mod: false, alt: false },
  { code: "KeyO", mod: true, alt: false },
  { code: "Enter", mod: true, alt: false },
  { code: "KeyV", mod: true, alt: false },
  { code: "KeyA", mod: true, alt: false },
  { code: "KeyC", mod: true, alt: false },
  { code: "KeyX", mod: true, alt: false },
  { code: "KeyZ", mod: true, alt: false },
  { code: "KeyT", mod: true, alt: false },
  { code: "KeyW", mod: true, alt: false },
  { code: "Tab", mod: true, alt: false },
  { code: "ArrowLeft", mod: false, alt: true },
  { code: "ArrowRight", mod: false, alt: true },
];

export const MAX_COMBOS = 3;

export const defaultCombo = (id: string): KeyCombo => EDITABLE_SHORTCUTS.find((s) => s.id === id)!.combo;
export const combosOf = (id: string): KeyCombo[] => [state.settings.shortcuts[id] ?? defaultCombo(id)].flat();
// Tooltips and menus have room for one, so they show the first.
export const comboOf = (id: string): KeyCombo => combosOf(id)[0] ?? defaultCombo(id);

export const same = (a: KeyCombo, b: KeyCombo) => a.code === b.code && a.mod === b.mod && a.alt === b.alt;

// The name of whatever already uses the combo, so the page can say why it was refused.
export function conflictWith(combo: KeyCombo, exceptId: string): string | null {
  if (FIXED_SHORTCUTS.some((f) => same(f, combo))) return "a fixed shortcut";
  return EDITABLE_SHORTCUTS.find((s) => s.id !== exceptId && combosOf(s.id).some((c) => same(c, combo)))?.label ?? null;
}

export const isField = (t: EventTarget | null) =>
  t instanceof HTMLElement && (t.isContentEditable || ["INPUT", "TEXTAREA", "SELECT"].includes(t.tagName));

const onViews = (t: EventTarget | null) => t === document.body || (t instanceof Element && t.closest(".tree-host, .nav-pane") !== null);

export const overlayOpen = () => document.querySelector('dialog[open], [role="menu"]') !== null;

function bindings(go: ShortcutTargets): Binding[] {
  const withSelected = (fn: (n: NonNullable<ReturnType<typeof selectedNode>>) => void) => () => {
    const n = selectedNode();
    if (n) fn(n);
  };
  const runs: Record<string, () => void> = {
    ...(({ pickView: _, ...rest }) => rest)(go),
    newNode: withSelected((n) => n.actions.addNext && void addNext(n, "node")),
    newWorknode: withSelected((n) => n.actions.addNext && n.relParts.length > 1 && void addNext(n, "worknode")),
    toggleFavorite: favoriteActed,
    splitTab: openSplit,
    duplicateTab: () => duplicateTab(),
    openBatch: openBatchHere,
  };
  return [
    ...EDITABLE_SHORTCUTS.flatMap((s) => combosOf(s.id).map((combo) => ({ ...combo, plain: false, inFields: !NOT_IN_FIELDS.has(s.id), run: runs[s.id]! }))),
    {
      code: "Delete",
      mod: false,
      alt: false,
      plain: true,
      inFields: false,
      // The key deletes picked items, never the folder a view stands in.
      run: () => {
        if (!standingInSelection()) deleteActed();
      },
    },
    { code: "KeyO", mod: true, alt: false, plain: false, inFields: false, run: go.openSelected },
    { code: "Enter", mod: true, alt: false, plain: false, inFields: false, run: go.openSelected },
    { code: "KeyV", mod: true, alt: false, plain: false, inFields: false, run: pasteHere },
    { code: "KeyA", mod: true, alt: false, plain: false, inFields: false, run: selectAll },
    { code: "KeyC", mod: true, alt: false, plain: false, inFields: false, run: () => void putOnClipboard(actedNodes(), false) },
    { code: "KeyX", mod: true, alt: false, plain: false, inFields: false, run: () => void putOnClipboard(actedNodes(), true) },
    { code: "KeyZ", mod: true, alt: false, plain: false, inFields: false, run: () => void undoLast() },
    { code: "KeyT", mod: true, alt: false, plain: false, inFields: true, run: go.newTab },
    { code: "KeyW", mod: true, alt: false, plain: false, inFields: true, run: go.closeTab },
    { code: "Tab", mod: true, alt: false, plain: false, inFields: true, run: go.nextTab },
  ];
}

// The webview's own keys are no part of the app; only its inspector (F12, Ctrl+Shift+I) and Ctrl +/- zoom stay.
const BROWSER_KEYS = new Set(["mod:KeyG", "mod+shift:KeyG", ":F3", "shift:F3", "mod:KeyP", "mod+shift:KeyP", ":F2", ":F7", "mod:Digit0", "mod:Numpad0", "alt:ArrowLeft", "alt:ArrowRight", ":BrowserBack", ":BrowserForward", "mod+shift:KeyS", "mod:KeyH", "mod:KeyJ", "mod:KeyU", "mod:KeyR", "mod+shift:KeyR", ":F5", "shift:F5", "mod:F5", "mod+shift:KeyJ", "mod+shift:KeyC"]);
const keyName = (ev: KeyboardEvent): string => `${ev.ctrlKey || ev.metaKey ? "mod" : ""}${(ev.ctrlKey || ev.metaKey) && ev.shiftKey ? "+" : ""}${ev.shiftKey ? "shift" : ""}${ev.altKey ? "alt" : ""}:${ev.code}`;

export function installShortcuts(go: ShortcutTargets): void {
  // Ctrl and the wheel would zoom the whole page; views that zoom themselves take the wheel first.
  document.addEventListener("wheel", (ev) => {
    if (ev.ctrlKey && !ev.defaultPrevented) ev.preventDefault();
  }, { passive: false });
  // The mouse's back and forward buttons would move the webview's history.
  document.addEventListener("mouseup", (ev) => {
    if (ev.button === 3 || ev.button === 4) ev.preventDefault();
  });
  document.addEventListener("keydown", (ev) => {
    if (ev.defaultPrevented || overlayOpen()) return;
    const mod = ev.ctrlKey || ev.metaKey;
    // As in Explorer, Ctrl+Shift and a digit picks a view in the order the view menu lists them; held modifiers let digits follow one another.
    const digit = /^Digit([1-9])$/.exec(ev.code);
    if (mod && ev.shiftKey && !ev.altKey && digit) {
      ev.preventDefault();
      go.pickView(Number(digit[1]) - 1);
      return;
    }
    // Shifted combos are no table entries, so this one opens the Advanced Search tab from anywhere, text fields included.
    if (mod && ev.shiftKey && !ev.altKey && ev.code === "KeyF") {
      ev.preventDefault();
      go.searchFiles();
      return;
    }
    const hit = ev.shiftKey ? undefined : bindings(go).find((b) => b.code === ev.code && b.mod === mod && b.alt === ev.altKey);
    if (!hit) {
      if (BROWSER_KEYS.has(keyName(ev))) ev.preventDefault();
      return;
    }
    if (hit.plain && !onViews(ev.target)) return;
    // A batch tick box keeps the focus after a click, and it has no text of its own to undo.
    const tick = hit.code === "KeyZ" && ev.target instanceof Element && ev.target.matches(".batch [type='checkbox'], .automation-batch [type='checkbox']");
    if (!hit.inFields && !tick && isField(ev.target)) return;
    // Text the user selected, such as an error in the status line, copies as text instead of the selected folders.
    if (hit.code === "KeyC" && hit.mod && window.getSelection()?.toString()) return;
    ev.preventDefault();
    hit.run();
  });
}

// Ctrl+A marks every item of the folder the selection stands in, instead of selecting the page's text.
function siblings(): TreeNode[] {
  const parent = activeColumnKey();
  if (isSystemRoot(parent)) return virtualRoot(state.virtual) === parent ? virtualNodes() : (state.system[parent] ?? []);
  if (parent === "") return state.virtual !== null ? virtualNodes() : (state.tree?.nodes ?? []);
  return findNode(parent.split("/"))?.children ?? [];
}

function selectAll(): void {
  const keys = listed(siblings()).map((n) => keyOf(n.relParts));
  if (keys.length > 0) selectKeys(keys);
}
