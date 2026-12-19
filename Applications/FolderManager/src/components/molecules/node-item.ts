// What every view item shows the same way: its key, selection, missing, locked and reserved marks, and its tooltip.
import { clickSelect, isSelected, keyOf, startEdit, state } from "../../services/store/state";
import { nodeSummary } from "../../services/store/node-info";
import { openFolder } from "../../hooks/path-actions";
import { countOnHover } from "../../hooks/item-count";
import { formatSize } from "../windows/views/details-cells";
import type { TreeNode } from "../../services/ipc/types";

// Explorer's slow double click: a click on the name of the only selected item, held apart from a double click, renames it.
const SLOW_CLICK_MS = 600;

const sizeLabel = (n: TreeNode): string => (!n.file || n.stamps.size === null ? "" : ` · ${n.stamps.size === 0 ? "Empty" : formatSize(n.stamps.size)}`);

export function markNodeItem(item: HTMLElement, n: TreeNode): void {
  const key = keyOf(n.relParts);
  const selected = isSelected(key);
  item.dataset.key = key;
  item.setAttribute("aria-selected", String(selected));
  if (selected) item.classList.add("selected");
  if (n.ghost) {
    item.classList.add("ghost");
    item.setAttribute("aria-label", `${n.name} (missing on disk)`);
  }
  item.classList.toggle("locked", n.locked);
  item.classList.toggle("reserved", n.reserved);
  item.classList.toggle("concealed", n.concealed);
  item.classList.toggle("rev", n.nodeType?.base === "REV");
  item.title = nodeSummary(n) + sizeLabel(n);
  countOnHover(item, n);
  renameOnSlowClick(item, n, key);
}

// What each view's rows were last built from, so a repaint that only moves the selection keeps them instead of building them again.
const drawn = new WeakMap<Element, { look: unknown[]; keys: string[]; key: string | null }>();

// True when the rows under `root` were built from the same `look` and only the selection moved since; they then take the new marks and `tabbable` the Tab stop.
export function keepRows(root: Element, calm: boolean, look: unknown[], tabbable: string | null): boolean {
  const last = drawn.get(root);
  drawn.set(root, { look, keys: state.selectedKeys, key: state.selectedKey });
  // The root's entry tiles and the manage boxes follow other state, so only a move between two selected items keeps the rows.
  if (!calm || !last || last.key === null || state.selectedKey === null || state.marked !== null || state.managing !== null) return false;
  if ((last.keys === state.selectedKeys && last.key === state.selectedKey) || last.look.length !== look.length || look.some((v, i) => v !== last.look[i])) return false;
  for (const item of root.children) {
    if (!(item instanceof HTMLElement) || item.dataset.key === undefined) continue;
    const selected = isSelected(item.dataset.key);
    item.classList.toggle("selected", selected);
    item.setAttribute("aria-selected", String(selected));
    item.tabIndex = item.dataset.key === tabbable ? 0 : -1;
  }
  return true;
}

function renameOnSlowClick(item: HTMLElement, n: TreeNode, key: string): void {
  let wasOnly = false;
  let timer: number | undefined;
  item.addEventListener("pointerdown", () => { wasOnly = state.selectedKeys.length === 1 && isSelected(key); });
  item.addEventListener("click", (ev) => {
    window.clearTimeout(timer);
    const onName = ev.target instanceof Element && ev.target.closest(".name-text") !== null;
    if (!wasOnly || !onName || ev.detail > 1 || ev.ctrlKey || ev.shiftKey) return;
    timer = window.setTimeout(() => {
      if (state.selectedKeys.length === 1 && isSelected(key)) startEdit(n.relParts);
    }, SLOW_CLICK_MS);
  });
  item.addEventListener("dblclick", () => window.clearTimeout(timer));
}

export function openOnDouble(n: TreeNode): void {
  if (n.file) void openFolder(n);
}

// Ctrl and Shift extend the selection over the listed keys; a plain click runs `pick`.
export function onItemClick(item: HTMLElement, n: TreeNode, keys: () => string[], pick: () => void, ignore?: (ev: MouseEvent) => boolean): void {
  item.addEventListener("click", (ev) => {
    if (ignore?.(ev)) return;
    if (ev.ctrlKey || ev.shiftKey) clickSelect(n.relParts, keys(), { ctrl: ev.ctrlKey, shift: ev.shiftKey });
    else pick();
  });
}
