// A tab's second pane: the store only holds the focused pane, so the other one is parked here and swapped in to render.
import { el } from "../components/dom";
import { reportError } from "../components/organisms/bars/status-line";
import { listChildren } from "../services/ipc/api";
import type { Place } from "../services/store/place";
import { findNode, isVirtualShown, keyOf, notify, state, type VirtualId } from "../services/store/state";
import { virtualKeys } from "../services/store/virtual";
import type { ViewSwitcher } from "./view-switch";
import type { TabNavigator, Trail } from "./tabs";

type Parked = Pick<typeof state, "selectedKey" | "selectedKeys" | "expanded" | "virtual" | "virtualKeys" | "via" | "pasteKey" | "editing">;

export interface Split {
  other: Parked;
  trail: Trail;
  view: string;
  right: boolean;
  // Width of the left pane, in percent.
  ratio: number;
  // The parked pane has no place yet and shows the picker; the focused pane is never the empty one.
  empty: boolean;
  // The parked pane's folder on screen, read while its state is in the store.
  shown?: string | null;
  // A folder its view must show on its next paint, as a new pane's view would read the folder from the selection.
  showing?: string | null;
}

export interface SavedSplit {
  key: string | null;
  virtual?: VirtualId | null;
  via?: string | null;
  view: string;
  right: boolean;
  ratio: number;
  empty?: boolean;
  shown?: string | null;
}

interface Pane {
  host: HTMLElement;
  views: ViewSwitcher;
}

type PaneNavigator = Pick<TabNavigator, "trail" | "setTrail">;

const read = (): Parked => {
  const { selectedKey, selectedKeys, expanded, virtual, virtualKeys, via, pasteKey, editing } = state;
  return { selectedKey, selectedKeys, expanded, virtual, virtualKeys, via, pasteKey, editing };
};

let left: Pane | null = null;
let right: Pane | null = null;
let navigator: PaneNavigator | null = null;
let split: Split | null = null;
let renderingOther = false;

const MIN_RATIO = 15;
const KEY_STEP = 5;
const divider = el("div", { class: "pane-divider", role: "separator", "aria-orientation": "vertical", "aria-label": "Resize split", tabindex: "0" });

const focusedPane = () => (split?.right ? right : left);
// Only valid for the pane whose state is in the store, as a folder view reads the selection from there.
const paneShown = (pane: Pane | null): string | null | undefined => {
  const open = pane?.views.current().openFolder?.();
  return open === undefined ? undefined : open && keyOf(open.relParts);
};
const otherPane = () => (split?.right ? left : right);

function setRatio(value: number): void {
  if (!split) return;
  split.ratio = Math.min(Math.max(value, MIN_RATIO), 100 - MIN_RATIO);
  showPanes();
}

function dragDivider(down: PointerEvent): void {
  const bar = divider.parentElement?.getBoundingClientRect();
  if (!bar) return;
  down.preventDefault();
  const move = (ev: PointerEvent) => setRatio(((ev.clientX - bar.left) / bar.width) * 100);
  const end = () => {
    window.removeEventListener("pointermove", move);
    window.removeEventListener("pointerup", end);
    window.removeEventListener("pointercancel", end);
  };
  window.addEventListener("pointermove", move);
  window.addEventListener("pointerup", end);
  window.addEventListener("pointercancel", end);
}

function showPanes(): void {
  if (right) right.host.hidden = split === null;
  divider.hidden = split === null;
  divider.setAttribute("aria-valuenow", String(Math.round(split?.ratio ?? 50)));
  const hollow = split?.empty ? otherPane() : null;
  if (left) left.host.inert = left === hollow;
  if (right) right.host.inert = right === hollow;
  if (left) left.host.style.flex = split ? `0 0 calc(${split.ratio}% - 5px)` : "";
  left?.host.classList.toggle("focused", split !== null && !split.right);
  right?.host.classList.toggle("focused", split !== null && split.right);
}

export function bindPanes(a: Pane, b: Pane, nav: PaneNavigator): void {
  left = a;
  right = b;
  navigator = nav;
  a.host.after(divider);
  divider.addEventListener("pointerdown", dragDivider);
  divider.addEventListener("keydown", (ev) => {
    if (ev.key === "ArrowLeft") setRatio((split?.ratio ?? 50) - KEY_STEP);
    if (ev.key === "ArrowRight") setRatio((split?.ratio ?? 50) + KEY_STEP);
  });
  a.host.addEventListener("pointerdown", () => focusPane(false), { capture: true });
  b.host.addEventListener("pointerdown", () => focusPane(true), { capture: true });
  showPanes();
}

export function focusedViews(modes: ViewSwitcher["modes"]): ViewSwitcher {
  return {
    modes,
    current: () => {
      const views = focusedPane()?.views;
      if (!views) throw new Error("Panes are not bound");
      return views.current();
    },
    switchTo: (id) => focusedPane()?.views.switchTo(id),
  };
}

export const currentSplit = () => split;
// The batch covers one pane only, so it asks for that pane by side.
export const paneOn = (onRight: boolean): Pane | null => (onRight ? (split ? right : null) : left);

// Where a pane stands: the store holds the focused one, the split keeps the other parked.
export function paneLocation(onRight: boolean): { key: string | null; virtual: VirtualId | null; shown: string | null | undefined } {
  if (!split || split.right === onRight) return { key: state.selectedKey, virtual: state.virtual, shown: state.shownNow };
  return { key: split.other.selectedKey, virtual: split.other.virtual, shown: split.shown };
}
export const isRenderingOther = () => renderingOther;

// A change of tab brings that tab's panes, whose views must be back before it renders.
export function restoreSplit(next: Split | null): void {
  split = next;
  if (next) otherPane()?.views.switchTo(next.view);
  showPanes();
  void loadRestored(next);
}

// A native folder's list comes first, as the selection below it is found through it.
async function loadRestored(next: Split | null): Promise<void> {
  if (next && next.other.virtual !== null && next.other.virtualKeys.length === 0) {
    try {
      await loadOtherVirtual();
    } catch (e) {
      reportError("warning", e);
    }
    notify();
  }
  await loadOther();
}

// A search and the board do not outlive the session as half of a tab.
const lasting = (id: VirtualId | null | undefined): VirtualId | null => (id && id !== "search" && id !== "board" && isVirtualShown(id) ? id : null);

export const savedSplit = (s: Split | null): SavedSplit | null => s && { key: s.other.selectedKey, virtual: s.other.virtual, via: s.other.via, view: s.view, right: s.right, ratio: s.ratio, empty: s.empty, shown: s.shown };

export function parkedSplit({ key: savedKey, virtual: savedVirtual, via, view, right: onRight, ratio, empty, shown: savedShown }: SavedSplit): Split {
  const virtual = lasting(savedVirtual);
  // An entry hidden since takes its place with it.
  const key = savedVirtual && virtual === null ? null : savedKey;
  const parts = key?.split("/") ?? [];
  const expanded = new Set(parts.map((_, i) => parts.slice(0, i + 1).join("/")));
  const shown = key === savedKey ? savedShown : undefined;
  return { other: { selectedKey: key, selectedKeys: key === null ? [] : [key], expanded, virtual, virtualKeys: [], via: virtual === null ? null : (via ?? null), pasteKey: null, editing: null }, trail: { history: [], at: -1 }, view, right: onRight, ratio, empty: empty ?? false, shown, showing: shown };
}

// The parked pane may stand deeper than anything the focused pane loaded.
export async function loadOther(): Promise<void> {
  const parts = split?.other.selectedKey?.split("/") ?? [];
  let loaded = false;
  try {
    for (let i = 1; i <= parts.length; i++) {
      const n = findNode(parts.slice(0, i));
      if (!n || n.children !== null || !n.hasChildren) continue;
      n.children = await listChildren(n.relParts);
      loaded = true;
    }
  } catch (e) {
    reportError("warning", e);
  }
  if (loaded) notify();
}

// Read without swapping the parked state in, as the user may act on the focused pane while the list loads.
export async function loadOtherVirtual(): Promise<void> {
  const id = split?.other.virtual ?? null;
  if (id === null) return;
  const keys = await virtualKeys(id);
  if (split?.other.virtual === id) split.other.virtualKeys = keys;
}

// The graph is too wide for half a window, so a half opens in the default view instead.
function halfView(id: string): string {
  const fallback = state.settings.startView === "continue" || state.settings.startView === "graph" ? "columns" : state.settings.startView;
  return id === "graph" ? fallback : id;
}

function createSplit(empty: boolean): void {
  if (split || !focusedPane()) return;
  const view = halfView(focusedPane()?.views.current().id ?? "");
  const other = empty ? parkedSplit({ key: null, view, right: false, ratio: 50 }).other : { ...read(), expanded: new Set(state.expanded), editing: null };
  const shown = empty ? undefined : paneShown(focusedPane());
  split = { other, trail: { history: [], at: -1 }, view, right: false, ratio: 50, empty, shown, showing: shown };
  otherPane()?.views.switchTo(view);
  showPanes();
  notify();
}

export const openSplit = (): void => createSplit(true);
// A place is about to be opened in the new half, so it starts on the current one instead of the picker.
export const openSplitOnCurrent = (): void => createSplit(false);

// Puts a place in the empty half; the tab it came from is the caller's to remove.
export function fillOther(place: Place, expanded: Set<string>, trail: Trail, view?: string, shown?: string | null): void {
  if (!split?.empty) return;
  const { key } = place;
  split.shown = shown;
  split.showing = shown;
  split.other = { selectedKey: key, selectedKeys: key === null ? [] : [key], expanded: new Set(expanded), virtual: place.virtual, virtualKeys: [], via: place.via, pasteKey: null, editing: null };
  split.trail = trail;
  split.view = halfView(view ?? split.view);
  split.empty = false;
  otherPane()?.views.switchTo(split.view);
  showPanes();
  notify();
  Promise.all([loadOther(), loadOtherVirtual()]).then(notify).catch((e) => reportError("warning", e));
}

export function focusPane(toRight: boolean): void {
  if (!split || !navigator || split.right === toRight || split.empty) return;
  const here = read();
  const shown = paneShown(focusedPane());
  const trail = navigator.trail();
  const view = focusedPane()?.views.current().id ?? split.view;
  Object.assign(state, split.other);
  if (split.showing !== undefined) state.showing = split.showing;
  split.showing = undefined;
  navigator.setTrail(split.trail);
  split.other = { ...here, editing: null };
  split.shown = shown;
  split.trail = trail;
  split.view = view;
  split.right = toRight;
  showPanes();
  notify();
}

export function closeSplit(): void {
  focusPane(false);
  split = null;
  showPanes();
  notify();
}

// Closing a half leaves the other one as the plain tab; with an empty half there is nothing to keep but the filled one.
export function closeHalf(onRight: boolean): void {
  if (!split || !right || !left) return;
  if (split.empty || onRight) return closeSplit();
  focusPane(true);
  const view = right.views.current().id;
  split = null;
  left.views.switchTo(view);
  showPanes();
  notify();
}

export function renderOther(): void {
  if (!split || split.empty) return;
  const here = read();
  const showing = state.showing;
  renderingOther = true;
  Object.assign(state, split.other);
  if (split.showing !== undefined) state.showing = split.showing;
  try {
    otherPane()?.views.current().render();
  } finally {
    split.shown = paneShown(otherPane());
    split.showing = undefined;
    state.showing = showing;
    split.other = read();
    Object.assign(state, here);
    renderingOther = false;
  }
}
