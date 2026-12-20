// Board filters beyond the category: owner, status and tag, kept for the open board only.
import type { TreeNode } from "../ipc/types";
import { ownersOf, tagsOf } from "./node-info";

export type FilterKey = "owner" | "status" | "tag";
export type BoardFilters = Record<FilterKey, Set<string>>;

export const NO_OWNER = "";

export const emptyFilters = (): BoardFilters => ({ owner: new Set(), status: new Set(), tag: new Set() });

let active = emptyFilters();

export const boardFilters = (): BoardFilters => active;
export const resetBoardFilters = (): void => { active = emptyFilters(); };
export const filterCount = (f: BoardFilters = active): number => f.owner.size + f.status.size + f.tag.size;

export function toggleFilter(key: FilterKey, value: string): void {
  if (!active[key].delete(value)) active[key].add(value);
}

const valuesOf = (n: TreeNode, key: FilterKey): string[] => {
  if (key === "status") return n.status ? [n.status] : [];
  if (key === "tag") return tagsOf(n).map((t) => t.toLowerCase());
  const owners = ownersOf(n);
  return owners.length > 0 ? owners : [NO_OWNER];
};

// Values of one filter inside a filter match any of them; the filters together must all match.
export function matchesFilters(n: TreeNode, f: BoardFilters): boolean {
  return (Object.keys(f) as FilterKey[]).every((key) => f[key].size === 0 || valuesOf(n, key).some((v) => f[key].has(v)));
}

export const narrowByFilters = (nodes: TreeNode[], f: BoardFilters = active): TreeNode[] => (filterCount(f) === 0 ? nodes : nodes.filter((n) => matchesFilters(n, f)));

// Values found on the given cards for one filter, sorted; the empty owner stands for "No owner".
export function facetValues(nodes: TreeNode[], key: FilterKey): string[] {
  const found = new Set(nodes.flatMap((n) => valuesOf(n, key)));
  return [...found].sort((a, b) => (a === NO_OWNER ? 1 : b === NO_OWNER ? -1 : a.localeCompare(b)));
}
