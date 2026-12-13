// The in-folder search of a tab: the folder it looks in, the typed query and its hits, which the views show in place of the folder's contents.
import type { TreeNode } from "../ipc/types";
import { steady } from "./sort";
import { findNode, notify, state } from "./state";

export interface ScopeFilter {
  scope: string;
  query: string;
  terms: string[];
  keys: string[];
  hits: Set<string>;
  searching: boolean;
  // Counts the queries, so a search that a newer one overtook drops its late hits.
  run: number;
  // The selection from before the first hit was shown; it comes back when the query is erased.
  restore: { key: string | null; keys: string[] } | null;
  // The view the tab was on before the search took it off Graph, and the one it was moved to.
  swap: { before: string; set: string } | null;
  // Set once the filter was dropped, so a view change made for it can be told apart from a tab switch.
  ended: boolean;
}

// The filter of the tab on screen; a tab in the background keeps its own.
let current: ScopeFilter | null = null;

export const currentFilter = (): ScopeFilter | null => current;

export const termsOf = (query: string): string[] => query.toLowerCase().split(/\s+/).map((t) => t.replace(/"/g, "")).filter(Boolean);

export const armFilter = (scope: string): void => {
  current = { scope, query: "", terms: [], keys: [], hits: new Set(), searching: false, run: 0, restore: null, swap: null, ended: false };
};

export const showFilter = (filter: ScopeFilter | null | undefined): void => {
  current = filter ?? null;
};

// The folder whose contents the hits replace, while a query is typed after the chip.
export const activeScope = (): string | null => (current !== null && current.terms.length > 0 ? current.scope : null);

export const filterQuery = (): string => (activeScope() === null ? "" : (current?.query.trim() ?? ""));

export const filterSearching = (): boolean => current?.searching === true;

// Only the nodes found by the query carry the highlight, wherever the tree shows them.
export const hitTerms = (key: string): string[] => (current !== null && current.hits.has(key) ? current.terms : []);

const found = new WeakMap<string[], TreeNode[]>();

export function filterNodes(): TreeNode[] {
  const keys = current?.keys ?? [];
  const nodes = steady(found.get(keys), keys.flatMap((key) => findNode(key.split("/")) ?? []));
  found.set(keys, nodes);
  return nodes;
}

function restoreSelection(filter: ScopeFilter): void {
  if (!filter.restore) return;
  state.selectedKey = filter.restore.key;
  state.selectedKeys = filter.restore.keys;
  filter.restore = null;
}

function reset(filter: ScopeFilter): void {
  filter.run++;
  filter.searching = false;
  filter.keys = [];
  filter.hits = new Set();
}

export function setFilterQuery(query: string): void {
  const filter = current;
  if (!filter) return;
  const was = filter.terms.length > 0;
  filter.query = query;
  filter.terms = termsOf(query);
  if (!was && filter.terms.length > 0) filter.restore = { key: state.selectedKey, keys: [...state.selectedKeys] };
  if (filter.terms.length === 0) {
    reset(filter);
    restoreSelection(filter);
  }
  notify();
}

export function setHits(filter: ScopeFilter, keys: string[]): void {
  filter.keys = keys;
  filter.hits = new Set(keys);
  filter.searching = false;
  notify();
}

// Erasing the search puts the selection back; leaving for another place keeps the one the user just made.
export function clearFilter(restore = false): void {
  const filter = current;
  if (!filter) return;
  current = null;
  filter.ended = true;
  reset(filter);
  if (restore) restoreSelection(filter);
  notify();
}

// A selection outside the folder, or an entry opened in its place, means the user went elsewhere.
export function dropStaleFilter(): void {
  const key = state.selectedKey;
  if (current === null) return;
  if (state.virtual === null && (key === null || key === current.scope || key.startsWith(`${current.scope}/`))) return;
  reset(current);
  current.ended = true;
  current = null;
}
