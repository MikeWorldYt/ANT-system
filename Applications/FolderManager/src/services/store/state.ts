// Single in-memory store for the tree snapshot, selection and expansion.
import { listLevel } from "./listing";
import { favoritesFirst, foldersFirst, memoList, SORT_BYS, type ColumnSort, type SortBy } from "./sort";
import { readPref, savePref } from "./prefs";
import { isHexColor, type HexColor } from "./hex-color";
import { DOWNLOADS_ROOT, SYSTEM_ROOTS, inSystem, systemRootOf } from "../ipc/types";
import type { HiddenChoice, LevelPatch, TreeNode, TreeSnapshot } from "../ipc/types";

interface State {
  tree: TreeSnapshot | null;
  // Set by an explicit open, so a view that lists a folder enters this one instead of showing it among its siblings.
  entering: string | null;
  // The folder a restored place showed around its selection, which a view keeps instead of entering the selected folder.
  showing: string | null | undefined;
  // The folder the active view shows now, saved with the selection for the next launch.
  shownNow: string | null | undefined;
  selectedKey: string | null;
  // Every selected key, the primary one included; a plain click leaves just that one.
  selectedKeys: string[];
  // Folder the last click in the views landed on, "" for the storage root; Ctrl+V pastes there.
  pasteKey: string | null;
  expanded: Set<string>;
  busy: boolean;
  // Lists every review link so the hidden ones can be selected again, instead of only the shown ones.
  hidingLinks: boolean;
  // Folders deeper than this are shown but not indexed in the database.
  depthLimit: number;
  // The folder whose children the side panel lists for hiding, with each child's hidden state.
  managing: string[] | null;
  hiddenChoices: HiddenChoice[];
  editing: { key: string; draft: string; focused: boolean; view?: Element | null; error?: string } | null;
  // Order of each column, keyed by its parent's path ("" for the first one); the tree view has its own.
  sorts: Record<string, ColumnSort>;
  settings: Settings;
  // The open virtual root entry and the real folders it lists, gathered from the whole Storage.
  virtual: VirtualId | null;
  // A root entry stood on but not opened, so the side panel can describe it.
  marked: VirtualId | null;
  virtualKeys: string[];
  // The main category the board is narrowed to, with the Storage it was chosen in.
  boardCategory: { root: string; name: string } | null;
  // Each native folder read so far, by its root marker (DOWNLOADS_ROOT and the rest); their paths live outside `tree`.
  system: Record<string, TreeNode[]>;
  // The native folders besides Downloads that this machine has.
  systemFound: string[];
  // The listed entry the selection went through; inside FAVORITES the path stays symbolic below it.
  via: string | null;
}

export type VirtualId = "favorites" | "downloads" | "review" | "board" | "search" | "documents" | "pictures" | "music" | "videos" | "desktop";

// The entries that list a native folder, by the root marker of their paths.
const SYSTEM_VIRTUALS: Partial<Record<VirtualId, string>> = { downloads: DOWNLOADS_ROOT, documents: SYSTEM_ROOTS[0], pictures: SYSTEM_ROOTS[1], music: SYSTEM_ROOTS[2], videos: SYSTEM_ROOTS[3], desktop: SYSTEM_ROOTS[4] };

export const virtualRoot = (id: VirtualId | null): string | null => (id === null ? null : (SYSTEM_VIRTUALS[id] ?? null));

const BOARD_CATEGORY_PREF = "fm.board-category";

function readBoardCategory(): { root: string; name: string } | null {
  const raw = readPref(BOARD_CATEGORY_PREF);
  if (raw === null) return null;
  try {
    const { root, name } = JSON.parse(raw) as { root?: unknown; name?: unknown };
    return typeof root === "string" && typeof name === "string" ? { root, name } : null;
  } catch (e) {
    console.warn("Saved board category is unreadable", e);
    return null;
  }
}

const START_VIEWS: StartView[] = ["columns", "grid", "list", "details", "cards", "graph"];

export interface KeyCombo {
  code: string;
  mod: boolean;
  alt: boolean;
}

// One combo is saved bare, as every version before lists did.
export type SavedShortcuts = Record<string, KeyCombo | KeyCombo[]>;

export type OnLaunch = "continue" | "root";
export type BackupFrequency = "day" | "week" | "month";
export type Theme = "system" | "light" | "dark";
export type AccentId = "green" | "blue" | "purple" | "coral" | "gold";
export type AccentValue = AccentId | HexColor;
export type TextSize = "small" | "medium" | "large";
export type WindowEffect = "none" | "blur" | "acrylic";
export type TabView = "last" | "default";
export type StartView = "continue" | "columns" | "grid" | "list" | "details" | "cards" | "graph";

export interface Settings {
  pinFavorites: boolean;
  hideDone: boolean;
  hideDirectoryIdentifiers: boolean;
  confirmDelete: boolean;
  // In Batch mode a file dropped on a group is pinned to it; off, it only lands in the folder and the rules place it.
  batchDropToGroup: boolean;
  autoUpdate: boolean;
  installUpdates: boolean;
  betaUpdates: boolean;
  debugLogging: boolean;
  backupAuto: boolean;
  watchExternal: boolean;
  autoOpenColumns: boolean;
  showFavorites: boolean;
  showDownloads: boolean;
  showReview: boolean;
  showSystemFolders: boolean;
  mcpWrites: boolean;
  // Action kinds an AI agent may run without the confirmation dialog, as the dialog's title names them.
  mcpTrusted: string[];
  adminIdentifiers: boolean;
  theme: Theme;
  accent: AccentValue;
  iconColor: AccentValue;
  textSize: TextSize;
  // Percent of the workspace the desktop shows through; 0 keeps the window opaque.
  transparency: number;
  windowEffect: WindowEffect;
  // Percent of the remaining see-through that panels cover, so they always read more opaque than the workspace.
  panelOpacity: number;
  backupFrequency: BackupFrequency;
  backupKeep: number;
  // Empty means the default folder inside the Storage.
  backupFolder: string;
  onLaunch: OnLaunch;
  startView: StartView;
  tabView: TabView;
  // Only the shortcuts the user changed; the rest keep their defaults.
  shortcuts: SavedShortcuts;
}

export type { ColumnSort, SortBy };

const SORTS_PREF = "fm.sorts";
const DEFAULT_SORT: ColumnSort = { by: "track", dir: "asc" };

function readSorts(): Record<string, ColumnSort> {
  try {
    const parsed: unknown = JSON.parse(readPref(SORTS_PREF) ?? "{}");
    if (typeof parsed !== "object" || parsed === null) return {};
    const sorts: Record<string, ColumnSort> = {};
    for (const [key, value] of Object.entries(parsed)) {
      const { by, dir } = (value ?? {}) as Partial<ColumnSort>;
      if (SORT_BYS.includes(by as SortBy) && (dir === "asc" || dir === "desc")) sorts[key] = { by: by as SortBy, dir };
    }
    return sorts;
  } catch (e) {
    console.warn("Saved column order is unreadable", e);
    return {};
  }
}

export const state: State = {
  tree: null,
  entering: null,
  showing: undefined,
  shownNow: undefined,
  selectedKey: null,
  selectedKeys: [],
  pasteKey: null,
  expanded: new Set(),
  busy: false,
  hidingLinks: false,
  depthLimit: 3,
  managing: null,
  hiddenChoices: [],
  editing: null,
  sorts: readSorts(),
  settings: { pinFavorites: true, hideDone: false, hideDirectoryIdentifiers: false, confirmDelete: true, batchDropToGroup: true, autoUpdate: true, installUpdates: true, betaUpdates: false, debugLogging: false, backupAuto: false, watchExternal: true, autoOpenColumns: false, showFavorites: true, showDownloads: true, showReview: true, showSystemFolders: false, mcpWrites: false, mcpTrusted: [], adminIdentifiers: false, theme: "dark", accent: "green", iconColor: "purple", textSize: "small", transparency: 8, windowEffect: "blur", panelOpacity: 33, backupFrequency: "day", backupKeep: 5, backupFolder: "", onLaunch: "continue", startView: "continue", tabView: "last", shortcuts: {} },
  virtual: null,
  marked: null,
  virtualKeys: [],
  boardCategory: readBoardCategory(),
  system: {},
  systemFound: [],
  via: null,
};

const listeners = new Set<() => void>();

export const keyOf = (parts: string[]) => parts.join("/");

export function subscribe(fn: () => void): () => void {
  listeners.add(fn);
  return () => listeners.delete(fn);
}

// Every repaint redraws all views, so the changes of one frame share a single one; a hidden window gets no frames.
let cancelPending: (() => void) | null = null;

export function notify(): void {
  if (cancelPending) return;
  if (document.hidden) {
    const timer = window.setTimeout(flushNotify, 0);
    cancelPending = () => window.clearTimeout(timer);
  } else {
    const frame = window.requestAnimationFrame(flushNotify);
    cancelPending = () => window.cancelAnimationFrame(frame);
  }
}

// For code that reads the drawn views right after a change.
export function flushNotify(): void {
  if (!cancelPending) return;
  cancelPending();
  cancelPending = null;
  listeners.forEach((fn) => fn());
}

// The nodes at the top of a path: the storage's, or a native folder's when the path starts with its marker.
const topLevel = (parts: string[]): TreeNode[] => {
  const root = systemRootOf(parts);
  return root ? (state.system[root] ?? []) : (state.tree?.nodes ?? []);
};

// A big native folder is looked up once per row on every paint, so long levels keep a name index; levels change in place too, so a hit is checked and a miss scans.
const INDEXED_FROM = 64;
const levelIndexes = new WeakMap<TreeNode[], Map<string, number>>();

function childNamed(level: TreeNode[], name: string): TreeNode | null {
  if (level.length < INDEXED_FROM) return level.find((n) => n.name === name) ?? null;
  const at = levelIndexes.get(level)?.get(name);
  if (at !== undefined && level[at]?.name === name) return level[at];
  const found = level.findIndex((n) => n.name === name);
  if (found < 0) return null;
  levelIndexes.set(level, new Map(level.map((n, i) => [n.name, i])));
  return level[found] ?? null;
}

export function findNode(parts: string[]): TreeNode | null {
  let level: TreeNode[] = topLevel(parts.slice(0, 1));
  let found: TreeNode | null = null;
  // A native folder's marker names the list itself, not a node in it.
  for (const part of inSystem(parts) ? parts.slice(1) : parts) {
    found = childNamed(level, part);
    if (!found) return null;
    level = found.children ?? [];
  }
  return found;
}

export function selectedNode(): TreeNode | null {
  return state.selectedKey === null ? null : findNode(state.selectedKey.split("/"));
}

// The keys are always replaced, never mutated, so the set is rebuilt only when the array changes.
let selectedSet: { keys: string[]; set: Set<string> } | null = null;

export function isSelected(key: string): boolean {
  if (selectedSet?.keys !== state.selectedKeys) selectedSet = { keys: state.selectedKeys, set: new Set(state.selectedKeys) };
  return selectedSet.set.has(key);
}

export function selectedNodes(): TreeNode[] {
  return state.selectedKeys.flatMap((key) => findNode(key.split("/")) ?? []);
}

// What a command acts on: every marked item when several are marked, else the item on the path.
export function actedNodes(): TreeNode[] {
  if (state.selectedKeys.length > 1) return selectedNodes();
  const n = selectedNode();
  return n ? [n] : [];
}

// A folder's selected contents travel with it, so only the outermost picks count.
export const outermost = (paths: string[][]): string[][] => paths.filter((p) => !paths.some((o) => o.length < p.length && o.every((part, i) => part === p[i])));

export const listed = memoList((nodes: TreeNode[]): TreeNode[] => {
  const shown = state.hidingLinks ? nodes : nodes.filter((n) => !n.hidden);
  return state.settings.hideDone ? shown.filter((n) => n.status !== "done" || inSelectedPath(n)) : shown;
}, () => `${state.hidingLinks}|${state.settings.hideDone && state.selectedKey}`);

export function toggleHidingLinks(): void {
  state.hidingLinks = !state.hidingLinks;
  notify();
}

const inSelectedPath = (n: TreeNode): boolean => {
  const key = keyOf(n.relParts);
  return state.selectedKey === key || (state.selectedKey?.startsWith(`${key}/`) ?? false);
};

export function visibleRows(nodes: TreeNode[] = state.tree?.nodes ?? []): TreeNode[] {
  const rows: TreeNode[] = [];
  const walk = (level: TreeNode[]) => {
    for (const n of foldersFirst(favoritesFirst(listed(level), state.settings.pinFavorites))) {
      rows.push(n);
      if (state.expanded.has(keyOf(n.relParts)) && n.children) walk(n.children);
    }
  };
  walk(nodes);
  return rows;
}

export const serializeSetting = (value: Settings[keyof Settings]): string => typeof value === "object" ? JSON.stringify(value) : String(value);

function readPercent(raw: string | undefined, min: number, fallback: number): number {
  const n = Number(raw);
  return raw && Number.isInteger(n) && n >= min && n <= 100 ? n : fallback;
}

function readShortcuts(raw: string | undefined): SavedShortcuts {
  if (!raw) return {};
  try {
    const saved = JSON.parse(raw) as SavedShortcuts;
    // Worknodes were named workboards, and a shortcut saved then keeps working.
    const legacy = saved.newWorkboard;
    if (legacy && !saved.newWorknode) saved.newWorknode = legacy;
    delete saved.newWorkboard;
    return saved;
  } catch (e) {
    console.warn("Saved shortcuts are unreadable", e);
    return {};
  }
}

function readTrusted(raw: string | undefined): string[] {
  if (!raw) return [];
  try {
    const saved: unknown = JSON.parse(raw);
    return Array.isArray(saved) ? saved.filter((t): t is string => typeof t === "string") : [];
  } catch (e) {
    console.warn("Saved trusted AI actions are unreadable", e);
    return [];
  }
}

export function applySettings(saved: Record<string, string>): void {
  state.settings.pinFavorites = saved.pinFavorites !== "false";
  state.settings.hideDone = saved.hideDone === "true";
  state.settings.hideDirectoryIdentifiers = saved.hideDirectoryIdentifiers === "true";
  state.settings.confirmDelete = saved.confirmDelete !== "false";
  state.settings.batchDropToGroup = saved.batchDropToGroup !== "false";
  state.settings.autoUpdate = saved.autoUpdate !== "false";
  state.settings.installUpdates = saved.installUpdates !== "false";
  state.settings.betaUpdates = saved.betaUpdates === "true";
  state.settings.debugLogging = saved.debugLogging === "true";
  state.settings.backupAuto = saved.backupAuto === "true";
  state.settings.watchExternal = saved.watchExternal !== "false";
  state.settings.autoOpenColumns = saved.autoOpenColumns === "true";
  state.settings.showFavorites = saved.showFavorites !== "false";
  state.settings.showDownloads = saved.showDownloads !== "false";
  state.settings.showReview = saved.showReview !== "false";
  state.settings.showSystemFolders = saved.showSystemFolders === "true";
  state.settings.mcpWrites = saved.mcpWrites === "true";
  state.settings.mcpTrusted = readTrusted(saved.mcpTrusted);
  state.settings.adminIdentifiers = saved.adminIdentifiers === "true";
  state.settings.theme = saved.theme === "light" || saved.theme === "system" ? saved.theme : "dark";
  state.settings.accent = isHexColor(saved.accent) || ["blue", "purple", "coral", "gold"].includes(saved.accent ?? "") ? (saved.accent as AccentValue) : "green";
  state.settings.iconColor = isHexColor(saved.iconColor) || ["green", "blue", "coral", "gold"].includes(saved.iconColor ?? "") ? (saved.iconColor as AccentValue) : "purple";
  state.settings.textSize = saved.textSize === "medium" || saved.textSize === "large" ? saved.textSize : "small";
  state.settings.transparency = readPercent(saved.transparency, 0, 8);
  // Older versions stored the effect as an on/off windowBlur switch.
  state.settings.windowEffect = saved.windowEffect === "none" || saved.windowEffect === "acrylic" ? saved.windowEffect : saved.windowEffect === undefined && saved.windowBlur === "false" ? "none" : "blur";
  state.settings.panelOpacity = readPercent(saved.panelOpacity, 10, 33);
  state.settings.backupFrequency = saved.backupFrequency === "week" || saved.backupFrequency === "month" ? saved.backupFrequency : "day";
  state.settings.backupKeep = Number(saved.backupKeep) > 0 ? Number(saved.backupKeep) : 5;
  state.settings.backupFolder = saved.backupFolder ?? "";
  state.settings.onLaunch = saved.onLaunch === "root" ? "root" : "continue";
  state.settings.tabView = saved.tabView === "default" ? "default" : "last";
  state.settings.startView = START_VIEWS.includes(saved.startView as StartView) ? (saved.startView as StartView) : "continue";
  state.settings.shortcuts = readShortcuts(saved.shortcuts);
}

const LAST_PREF = "fm.last";

export interface SavedPlace {
  key: string | null;
  shown?: string | null;
  virtual: VirtualId | null;
  via: string | null;
}

const SAVE_PLACE_MS = 300;
let writtenPlace = readPref(LAST_PREF);
let latestPlace = writtenPlace;
let placeTimer: number | undefined;

function readSaved(): (SavedPlace & { root?: string }) | null {
  // A place still waiting to be written is newer than the stored one.
  const raw = placeTimer === undefined ? readPref(LAST_PREF) : latestPlace;
  if (!raw) return null;
  try {
    return JSON.parse(raw) as SavedPlace & { root?: string };
  } catch (e) {
    console.warn("Saved selection is unreadable", e);
    return null;
  }
}

// The board selects nothing, so the place it was opened from is kept beside it.
export function rememberSelection(): void {
  // While busy the tree and selection can be half settled, as between loading a Storage and restoring its place; the notify that ends it saves.
  if (!state.tree || state.busy) return;
  const before = state.virtual === "board" ? readSaved() : null;
  const key = state.virtual === "board" ? (before?.root === state.tree.root ? (before.key ?? null) : null) : state.selectedKey;
  const place = JSON.stringify({ root: state.tree.root, key, shown: state.virtual === "board" ? before?.shown : state.shownNow, virtual: state.virtual, via: state.virtual === "board" ? null : state.via });
  if (place === latestPlace) return;
  latestPlace = place;
  window.clearTimeout(placeTimer);
  placeTimer = window.setTimeout(flushSelection, SAVE_PLACE_MS);
}

export function flushSelection(): void {
  window.clearTimeout(placeTimer);
  placeTimer = undefined;
  if (latestPlace === null || latestPlace === writtenPlace) return;
  savePref(LAST_PREF, latestPlace);
  writtenPlace = latestPlace;
}

// Where the user stood when the app closed, if it belongs to the Storage now open.
export function lastSelection(): SavedPlace | null {
  const saved = readSaved();
  if (!saved || !state.tree || saved.root !== state.tree.root) return null;
  return { key: saved.key ?? null, shown: saved.shown, virtual: saved.virtual ?? null, via: saved.via ?? null };
}

// A saved category that the open Storage no longer has filters nothing.
export function boardCategory(): string | null {
  const saved = state.boardCategory;
  return saved !== null && saved.root === state.tree?.root && state.tree.nodes.some((n) => n.name === saved.name && !n.file) ? saved.name : null;
}

export function setBoardCategory(name: string | null): void {
  if (!state.tree) return;
  state.boardCategory = name === null ? null : { root: state.tree.root, name };
  savePref(BOARD_CATEGORY_PREF, JSON.stringify(state.boardCategory));
  notify();
}

// Search hits come from all over the storage and have no track between them, so they sort by name until the user picks another.
export const SEARCH_SORT_KEY = "search";
export const sortOf = (columnKey: string): ColumnSort => state.sorts[columnKey] ?? (columnKey === SEARCH_SORT_KEY ? { by: "name", dir: "asc" } : DEFAULT_SORT);

// The column the selection stands in, or the first one when nothing is selected.
export const activeColumnKey = (): string => (state.virtual === "search" ? SEARCH_SORT_KEY : null) ?? state.selectedKey?.split("/").slice(0, -1).join("/") ?? virtualRoot(state.virtual) ?? "";

export function setColumnSort(columnKey: string, patch: Partial<ColumnSort>): void {
  state.sorts[columnKey] = { ...sortOf(columnKey), ...patch };
  savePref(SORTS_PREF, JSON.stringify(state.sorts));
  notify();
}

// Managing lasts while the managed folder or one of its direct children is selected; any other folder ends it.
function inManagedScope(key: string | null): boolean {
  if (key === null || state.managing === null) return true;
  const managed = keyOf(state.managing);
  const at = key.lastIndexOf("/");
  return key === managed || (at < 0 ? "" : key.slice(0, at)) === managed;
}

// Favorites, Downloads, Review and the other native folders can be switched off in the settings; the board has no switch. A native folder this machine lacks never shows.
export const isVirtualShown = (id: VirtualId): boolean => {
  if (id === "favorites") return state.settings.showFavorites;
  if (id === "downloads") return state.settings.showDownloads;
  if (id === "review") return state.settings.showReview;
  const root = virtualRoot(id);
  return root === null || (state.settings.showSystemFolders && state.systemFound.includes(root));
};

export function leaveVirtual(): void {
  state.virtual = null;
  state.virtualKeys = [];
  state.via = null;
}

// A virtual list stays open while one of its entries, or in FAVORITES and REVIEW something below the one entered, is selected.
function keepVirtual(key: string | null): boolean {
  if (key === null) return false;
  // Everything under a native folder belongs to its list; the entry it went through is the top-level one.
  const root = virtualRoot(state.virtual);
  if (root !== null && key.startsWith(`${root}/`)) {
    state.via = key.split("/").slice(0, 2).join("/");
    return true;
  }
  if ((state.virtual === "favorites" || state.virtual === "review") && state.via !== null && key.startsWith(`${state.via}/`)) return true;
  if (!state.virtualKeys.includes(key)) return false;
  state.via = key;
  return true;
}

// Opens a virtual root entry with nothing selected, in one step so history sees a single move; the caller notifies once its list is on its way.
export function selectVirtual(id: VirtualId): void {
  if (state.virtual !== id) state.virtualKeys = [];
  state.virtual = id;
  state.via = null;
  state.selectedKey = null;
  state.selectedKeys = [];
}

export function select(parts: string[] | null): void {
  state.selectedKey = parts ? keyOf(parts) : null;
  state.selectedKeys = state.selectedKey === null ? [] : [state.selectedKey];
  rememberPlace();
  if (state.virtual !== null && !keepVirtual(state.selectedKey)) leaveVirtual();
  if (!inManagedScope(state.selectedKey)) {
    state.managing = null;
    state.hiddenChoices = [];
  }
  notify();
}

// Ctrl toggles one item; Shift selects the run from the anchor to it among the listed siblings.
export function clickSelect(parts: string[], siblings: string[], mods: { ctrl: boolean; shift: boolean }): void {
  const key = keyOf(parts);
  const anchor = state.selectedKey;
  // Level 1 folders are picked one at a time.
  if (parts.length === 1) {
    select(parts);
    return;
  }
  if (mods.shift && anchor !== null && siblings.includes(anchor) && siblings.includes(key)) {
    const a = siblings.indexOf(anchor);
    const b = siblings.indexOf(key);
    state.selectedKeys = siblings.slice(Math.min(a, b), Math.max(a, b) + 1);
  } else if (mods.ctrl) {
    if (isSelected(key)) {
      state.selectedKeys = state.selectedKeys.filter((k) => k !== key);
    } else {
      state.selectedKeys = [...state.selectedKeys, key];
      state.selectedKey = key;
    }
  } else {
    select(parts);
    return;
  }
  notify();
}

// A rubber band only marks items; the path (selectedKey) stays, so the open columns do not close.
export function selectKeys(keys: string[]): void {
  state.selectedKeys = keys;
  notify();
}

export function startEdit(parts: string[]): void {
  const node = findNode(parts);
  if (!node?.actions.rename || state.busy) return;
  state.editing = { key: keyOf(parts), draft: node.editableName, focused: false };
  select(parts);
}

export function stopEdit(): void {
  state.editing = null;
  notify();
}

// Expands every ancestor, loads what is missing and selects the folder.
// Walks down loading each level on the way, past the depth limit too; a folder renamed outside keeps its place through its id, and a gone one leaves its nearest parent.
export async function reveal(parts: string[]): Promise<void> {
  await hydrate();
  const resolved: string[] = [];
  let level: TreeNode[] = topLevel(parts.slice(0, 1));
  for (const part of inSystem(parts) ? parts.slice(1) : parts) {
    const id = inSystem(parts) ? null : idOf(part);
    const sameId = id === null ? [] : level.filter((n) => idOf(n.name) === id);
    const found = level.find((n) => n.name === part) ?? (sameId.length === 1 ? sameId[0] : undefined);
    if (!found) break;
    if (found.children === null && found.hasChildren && resolved.length + 1 < parts.length) found.children = await listLevel(found.relParts);
    resolved.push(found.name);
    level = found.children ?? [];
  }
  const path = inSystem(parts) && resolved.length > 0 ? [parts[0] ?? "", ...resolved] : resolved;
  for (let i = 1; i < path.length; i++) state.expanded.add(keyOf(path.slice(0, i)));
  select(path.length > 0 && findNode(path) ? path : null);
}

export function setBusy(busy: boolean): void {
  state.busy = busy;
  notify();
}

// A fresh listing stops a level or two down, so what `keep` names below it stays loaded instead of blanking the view that shows it.
export function carryLoaded(fresh: TreeNode[], old: TreeNode[], keep: (n: TreeNode) => boolean, carried: TreeNode[] = []): TreeNode[] {
  const oldByName = new Map(old.map((o) => [o.name, o]));
  return fresh.map((n) => {
    const loaded = oldByName.get(n.name)?.children ?? null;
    if (loaded === null || !n.hasChildren) return n;
    if (n.children !== null) return { ...n, children: carryLoaded(n.children, loaded, keep, carried) };
    if (!keep(n)) return n;
    const kept = { ...n, children: loaded };
    carried.push(kept);
    return kept;
  });
}

// Returns the nodes still showing their old rows, which the caller reads again.
export function setTree(tree: TreeSnapshot, keep: (n: TreeNode) => boolean): TreeNode[] {
  const carried: TreeNode[] = [];
  const old = state.tree?.root === tree.root ? state.tree.nodes : [];
  state.tree = { ...tree, nodes: carryLoaded(tree.nodes, old, keep, carried) };
  return carried;
}

// A rename outside the app keeps the id, so a stale path follows the one sibling that still has it.
const ID_PREFIX = /^(?:(?:PJ|PR|HW|CR|TK)\.\d+|\d+\.)/;
const idOf = (name: string): string | null => ID_PREFIX.exec(name)?.[0] ?? null;

function followPath(parts: string[]): string[] | null {
  const resolved: string[] = [];
  let level: TreeNode[] = topLevel(parts.slice(0, 1));
  for (const part of parts) {
    // File names in a native folder are not identifiers, so only an exact name is followed there.
    const id = inSystem(parts) ? null : idOf(part);
    let found = childNamed(level, part);
    if (!found && id !== null) {
      const sameId = level.filter((n) => idOf(n.name) === id);
      found = sameId.length === 1 ? (sameId[0] ?? null) : null;
    }
    if (!found) return null;
    resolved.push(found.name);
    level = found.children ?? [];
  }
  return resolved;
}

const followKey = (key: string): string | null => {
  const resolved = followPath(key.split("/"));
  return resolved ? keyOf(resolved) : null;
};

// Open folders are kept by path, so one renamed outside the app stays open under its new name.
export function followExpanded(): void {
  state.expanded = new Set([...state.expanded].map((key) => followKey(key) ?? key));
}

// Where the selected item sat among its siblings, so a rename or delete can land on whatever now holds that place.
let lastPlace: { key: string; index: number } | null = null;

const siblingsOf = (parts: string[]): TreeNode[] => {
  const parent = parts.length > 1 ? findNode(parts.slice(0, -1)) : null;
  return listed(parent ? (parent.children ?? []) : topLevel(parts.slice(0, 1)));
};

function rememberPlace(): void {
  const key = state.selectedKey;
  const index = key === null ? -1 : siblingsOf(key.split("/")).findIndex((n) => keyOf(n.relParts) === key);
  lastPlace = key !== null && index >= 0 ? { key, index } : null;
}

// The item itself when it can be followed, else what took its place among its siblings, else the nearest folder still there.
function nearestKey(key: string): string | null {
  const followed = followKey(key);
  if (followed) return followed;
  const parts = key.split("/");
  if (lastPlace?.key === key) {
    const siblings = siblingsOf(parts);
    const there = siblings[Math.min(lastPlace.index, siblings.length - 1)];
    if (there) return keyOf(there.relParts);
  }
  for (let i = parts.length - 1; i > 0; i--) if (findNode(parts.slice(0, i))) return keyOf(parts.slice(0, i));
  return null;
}

export function pruneSelection(): void {
  if (state.editing && !findNode(state.editing.key.split("/"))) state.editing = null;
  state.selectedKeys = [...new Set(state.selectedKeys.map(followKey).filter((key): key is string => key !== null))];
  if (state.selectedKey !== null) state.selectedKey = followKey(state.selectedKey) ?? (state.selectedKeys.at(-1) || nearestKey(state.selectedKey));
  if (state.selectedKeys.length === 0 && state.selectedKey !== null) state.selectedKeys = [state.selectedKey];
  if (state.via !== null) state.via = followKey(state.via);
  rememberPlace();
}

// Swaps in each parent's new children, keeping the loaded subtrees of untouched siblings; null when a parent is not loaded.
export function patchLevels(levels: LevelPatch[], keep: (n: TreeNode) => boolean): TreeNode[][] | null {
  if (!state.tree) return null;
  const patched: TreeNode[][] = [];
  for (const level of levels) {
    const parent = level.parent.length > 0 ? findNode(level.parent) : null;
    if (level.parent.length > 0 && !parent) return null;
    const old = parent ? (parent.children ?? []) : state.tree.nodes;
    const oldByName = new Map(old.map((o) => [o.name, o]));
    const children = level.children.map((n) => {
      const loaded = oldByName.get(n.name)?.children ?? null;
      if (!n.hasChildren || loaded === null) return n;
      return { ...n, children: n.children === null ? loaded : carryLoaded(n.children, loaded, keep) };
    });
    if (parent) {
      parent.hasChildren = level.hasChildren;
      parent.children = level.hasChildren ? children : null;
    } else {
      state.tree.nodes = children;
    }
    patched.push(children);
  }
  return patched;
}

// Loads children of every expanded node under `nodes` whose children are not fetched yet.
export async function hydrate(nodes: TreeNode[] = [...(state.tree?.nodes ?? []), ...Object.values(state.system).flat()]): Promise<void> {
  // Siblings are independent, so each level loads at once and the next one starts when its parents are in.
  let level = nodes;
  while (level.length > 0) {
    await Promise.all(
      level.map(async (n) => {
        // Preloaded levels are walked even when collapsed, so a deeper folder opened from the columns view still loads.
        if (n.children === null && n.hasChildren && state.expanded.has(keyOf(n.relParts))) n.children = await listLevel(n.relParts);
      }),
    );
    level = level.flatMap((n) => n.children ?? []);
  }
}
