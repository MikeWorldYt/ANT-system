// Every global keyboard shortcut in one table, so adding or changing one never means hunting through the views.
import { undoLast } from "./undo";
import { actedNodes, selectedNode, state, type KeyCombo } from "../services/store/state";
import { deleteActed, favoriteActed } from "./acted-nodes";
import { addNext } from "./ops";
import { pasteHere } from "./paste-target";
import { selectAll } from "./select-all";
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
];

const NOT_IN_FIELDS = new Set(["toggleSidePanel", "toggleNavPane", "toggleFavorite", "editDetails"]);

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
];

export const comboOf = (id: string): KeyCombo =>
  state.settings.shortcuts[id] ?? EDITABLE_SHORTCUTS.find((s) => s.id === id)!.combo;

const same = (a: KeyCombo, b: KeyCombo) => a.code === b.code && a.mod === b.mod && a.alt === b.alt;

// The name of whatever already uses the combo, so the page can say why it was refused.
export function conflictWith(combo: KeyCombo, exceptId: string): string | null {
  if (FIXED_SHORTCUTS.some((f) => same(f, combo))) return "a fixed shortcut";
  return EDITABLE_SHORTCUTS.find((s) => s.id !== exceptId && same(comboOf(s.id), combo))?.label ?? null;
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
    ...go,
    newNode: withSelected((n) => n.actions.addNext && void addNext(n, "node")),
    newWorknode: withSelected((n) => n.actions.addNext && n.relParts.length > 1 && void addNext(n, "worknode")),
    toggleFavorite: favoriteActed,
    splitTab: openSplit,
    duplicateTab: () => duplicateTab(),
  };
  return [
    ...EDITABLE_SHORTCUTS.map((s) => ({ ...comboOf(s.id), plain: false, inFields: !NOT_IN_FIELDS.has(s.id), run: runs[s.id]! })),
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

export function installShortcuts(go: ShortcutTargets): void {
  document.addEventListener("keydown", (ev) => {
    if (ev.defaultPrevented || ev.shiftKey || overlayOpen()) return;
    const mod = ev.ctrlKey || ev.metaKey;
    const hit = bindings(go).find((b) => b.code === ev.code && b.mod === mod && b.alt === ev.altKey);
    if (!hit) return;
    if (hit.plain && !onViews(ev.target)) return;
    if (!hit.inFields && isField(ev.target)) return;
    // Text the user selected, such as an error in the status line, copies as text instead of the selected folders.
    if (hit.code === "KeyC" && hit.mod && window.getSelection()?.toString()) return;
    ev.preventDefault();
    hit.run();
  });
}