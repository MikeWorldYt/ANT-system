// Virtual root entries list real folders from the whole Storage; their nodes are loaded into the tree without expanding it.
import { listChildren, listFavorites, listReview, listWorknodes } from "../ipc/api";
import { listLevel } from "./listing";
import { currentSearch } from "./advanced-search";
import { narrowByFilters } from "./board-filter";
import { arrangeReview } from "./review-list";
import { sortedForColumns, steady } from "./sort";
import { boardCategory, findNode, isVirtualShown, keyOf, SEARCH_SORT_KEY, sortOf, state, virtualRoot, type VirtualId } from "./state";
import type { TreeNode } from "../ipc/types";

// Rereading keeps what was already loaded below a folder that is still there, so an open path is not cut.
export function keepChildren(root: string, fresh: TreeNode[]): TreeNode[] {
  const loaded = new Map((state.system[root] ?? []).flatMap((o) => (o.children ? [[o.name, o.children] as const] : [])));
  return fresh.map((n) => ({ ...n, children: loaded.get(n.name) ?? null }));
}

// Each paint of a big native folder fills the tree's copy of it, so its list shows while the rest is read.
async function listSystemTop(root: string, onRows?: (keys: string[]) => void): Promise<string[][]> {
  const painted = (rows: TreeNode[]): void => {
    state.system[root] = keepChildren(root, rows);
    onRows?.(rows.map((n) => keyOf(n.relParts)));
  };
  const nodes = keepChildren(root, await listLevel([root], painted));
  state.system[root] = nodes;
  return nodes.map((n) => n.relParts);
}

const SOURCES: Partial<Record<VirtualId, () => Promise<string[][]>>> = { favorites: listFavorites, review: listReview, board: listWorknodes };

// Loads every level above the folder, so findNode, the details panel and the actions reach it like any shown folder.
export async function loadPath(parts: string[]): Promise<void> {
  let level = state.tree?.nodes ?? [];
  for (const part of parts.slice(0, -1)) {
    const n = level.find((x) => x.name === part);
    if (!n) return;
    if (n.children === null && n.hasChildren) n.children = await listChildren(n.relParts);
    level = n.children ?? [];
  }
}

export async function virtualKeys(id: VirtualId, onRows?: (keys: string[]) => void): Promise<string[]> {
  const root = virtualRoot(id);
  const paths = await (root !== null ? listSystemTop(root, onRows) : (SOURCES[id]?.() ?? Promise.resolve([])));
  for (const parts of paths) await loadPath(parts);
  return paths.filter((p) => findNode(p) !== null).map(keyOf);
}

export async function loadVirtual(): Promise<void> {
  const id = state.virtual;
  // A relist cuts the deep paths the search loaded, so they load again and only hits deleted since drop out, without walking the storage again.
  if (id === "search") {
    const job = currentSearch();
    for (const key of job.keys) await loadPath(key.split("/"));
    if (state.virtual === "search" && currentSearch() === job) state.virtualKeys = job.keys.filter((key) => findNode(key.split("/")) !== null);
    return;
  }
  if (id === null) return;
  const keys = await virtualKeys(id, (partial) => { if (state.virtual === id) state.virtualKeys = partial; });
  // Another entry may have been opened, or this one closed, while the list loaded.
  if (state.virtual === id) state.virtualKeys = keys;
}

// The rows are looked up again on every paint; keeping the last array while it holds the same rows lets the sort reuse its order.
const found = new WeakMap<string[], TreeNode[]>();

// An entry's folders in the order its list shows them.
function arrangeList(id: VirtualId, keys: string[]): TreeNode[] {
  const nodes = steady(found.get(keys), keys.flatMap((key) => findNode(key.split("/")) ?? []));
  found.set(keys, nodes);
  if (id === "review") return arrangeReview(nodes);
  if (id === "search") return sortedForColumns(nodes, sortOf(SEARCH_SORT_KEY), state.settings.pinFavorites);
  const root = virtualRoot(id);
  return root !== null ? sortedForColumns(nodes, sortOf(root), state.settings.pinFavorites) : nodes;
}

// The board narrows to one main category when the breadcrumb picks it.
function inCategory(nodes: TreeNode[]): TreeNode[] {
  const category = state.virtual === "board" ? boardCategory() : null;
  return category === null ? nodes : nodes.filter((n) => n.relParts[0] === category);
}

const narrowed = (nodes: TreeNode[]): TreeNode[] => (state.virtual === "board" ? narrowByFilters(inCategory(nodes)) : nodes);

export const virtualNodes = (): TreeNode[] => (state.virtual === null ? [] : narrowed(arrangeList(state.virtual, state.virtualKeys)));

// The board's cards before the toolbar filters, so each filter lists the values it can still pick.
export const boardPool = (): TreeNode[] => inCategory(arrangeList("board", state.virtualKeys));

// Every category with a card, so the picked one can still be switched or unpicked.
export const boardCategories = (): string[] => [...new Set(arrangeList("board", state.virtualKeys).map((n) => n.relParts[0] ?? ""))].sort();

// Entries unfolded in the navigation pane with the folders each lists, null while loading; apart from the entry open in the views.
const unfolded = new Map<VirtualId, string[] | null>();

export const isUnfolded = (id: VirtualId): boolean => unfolded.has(id);

export const unfoldLoading = (id: VirtualId): boolean => unfolded.get(id) === null;

export const unfoldedNodes = (id: VirtualId): TreeNode[] => arrangeList(id, unfolded.get(id) ?? []);

export const unfoldedRoots = (): string[] => [...unfolded.keys()].flatMap((id) => virtualRoot(id) ?? []);

export function setUnfolded(id: VirtualId, on: boolean): boolean {
  if (on === unfolded.has(id)) return false;
  if (on) unfolded.set(id, null);
  else unfolded.delete(id);
  return true;
}

export async function loadUnfolded(id: VirtualId): Promise<void> {
  const keys = await virtualKeys(id);
  // The entry may have been folded while its list loaded.
  if (unfolded.has(id)) unfolded.set(id, keys);
}

export async function loadUnfoldedLists(): Promise<void> {
  for (const id of [...unfolded.keys()]) if (isVirtualShown(id)) await loadUnfolded(id);
}
