// Pure list ordering shared by the store and the columns view.
import { STATUSES } from "./node-info";
import { folderSizeOf, sizesVersion } from "./folder-size";
import { inSystem, type TreeNode } from "../ipc/types";

export type SortBy = "track" | "name" | "status" | "modified" | "created" | "size";
export interface ColumnSort {
  by: SortBy;
  dir: "asc" | "desc";
}

export const SORT_BYS: readonly SortBy[] = ["track", "name", "status", "modified", "created", "size"];

// Support folders (REV., RES., TPL., SS., REC. and the 90/97/98 ids of older storages) and 998/999 stay at the end of a list whatever the sort direction.
export function isTail(name: string): boolean {
  return /^(REV|RES|TPL|SS|REC|ANT)\./i.test(name) || /^(90|97|98|998|999)\./.test(name);
}

// Downloads is not the storage, so its names follow no tail rule.
export const isTailNode = (n: TreeNode): boolean => !inSystem(n.relParts) && isTail(n.name);

const statusRank = (n: TreeNode): number => STATUSES.findIndex(([v]) => v === n.status) + 1 || STATUSES.length + 1;

const sortValue: Record<SortBy, (n: TreeNode) => string | number> = {
  // The backend already lists each level by its id or tracker number.
  track: () => 0,
  name: (n) => (n.editableName || n.name).toLocaleLowerCase(),
  status: statusRank,
  // Ghosts and links have no size or stamp, and a folder has one only once its total is known, so they sort as the smallest.
  modified: (n) => n.stamps.modified ?? -1,
  created: (n) => n.stamps.created ?? -1,
  size: (n) => n.stamps.size ?? folderSizeOf(n.relParts.join("/")) ?? -1,
};

// localeCompare with options builds a collator on every call, which dominates sorting long lists.
const byNumber = new Intl.Collator(undefined, { numeric: true });
const byNumberLoose = new Intl.Collator(undefined, { numeric: true, sensitivity: "base" });

const isPortfolio = (n: TreeNode): boolean => n.nodeType?.base === "OUT";

// Portfolios head every list, even above favorites; pinned favorites go above the rest, and the tail folders still close it.
export function favoritesFirst(nodes: TreeNode[], pin: boolean): TreeNode[] {
  const heads = nodes.filter(isPortfolio);
  const rest = nodes.filter((n) => !isPortfolio(n));
  if (!pin) return [...heads, ...rest];
  const body = rest.filter((n) => !isTailNode(n));
  return [...heads, ...body.filter((n) => n.favorite), ...body.filter((n) => !n.favorite), ...rest.filter(isTailNode)];
}

// Folders come before files in every list, whatever the sort direction.
export function foldersFirst(nodes: TreeNode[]): TreeNode[] {
  return [...nodes.filter((n) => !n.file), ...nodes.filter((n) => n.file)];
}

// A list rebuilt with the same rows keeps its old copy, so memos keyed on that copy still hit.
export function steady(prev: TreeNode[] | undefined, next: TreeNode[]): TreeNode[] {
  return prev !== undefined && prev.length === next.length && next.every((n, i) => n === prev[i]) ? prev : next;
}

// Every repaint asks for the same lists again, so a derived list is kept per source array until an input its key reads changes.
export function memoList<A extends unknown[]>(derive: (nodes: TreeNode[], ...args: A) => TreeNode[], keyOf: (...args: A) => string): (nodes: TreeNode[], ...args: A) => TreeNode[] {
  const memo = new WeakMap<TreeNode[], { key: string; out: TreeNode[] }>();
  return (nodes, ...args) => {
    const key = keyOf(...args);
    const hit = memo.get(nodes);
    if (hit?.key === key) return hit.out;
    const out = steady(hit?.out, derive(nodes, ...args));
    memo.set(nodes, { key, out });
    return out;
  };
}

// Ties keep the incoming name order, and the tail folders close the list in either direction, below the files too: they support the content, they are not part of it.
export const sortedForColumns = memoList(
  (nodes: TreeNode[], { by, dir }: ColumnSort, pin: boolean): TreeNode[] => {
    const tail = nodes.filter(isTailNode);
    const inTail = new Set(tail);
    const key = sortValue[by];
    // Each key is read once per node, not on every comparison, as lowercasing names and joining paths dominated long lists.
    const ordered = nodes
      .filter((n) => !inTail.has(n))
      .map((n) => ({ n, k: key(n) }))
      .sort(({ k: x }, { k: y }) => (typeof x === "string" && typeof y === "string" ? byNumber.compare(x, y) : x < y ? -1 : x > y ? 1 : 0))
      .map(({ n }) => n);
    if (dir === "desc") ordered.reverse();
    const listed = foldersFirst(favoritesFirst([...ordered, ...tail], pin));
    return [...listed.filter((n) => !inTail.has(n)), ...listed.filter((n) => inTail.has(n))];
  },
  // A size sort also reads the folder totals, which arrive after the listing.
  ({ by, dir }: ColumnSort, pin: boolean) => `${by}|${dir}|${pin}|${by === "size" ? sizesVersion() : ""}`,
);

// Board cards come from many folders, so the track is read from each name instead of the backend's per-level order.
export function sortedCards(nodes: TreeNode[], { by, dir }: ColumnSort): TreeNode[] {
  const text = (n: TreeNode) => (by === "name" ? n.editableName || n.name : n.name);
  const ordered = [...nodes].sort((a, b) =>
    by === "status" || by === "modified" || by === "created" || by === "size" ? Number(sortValue[by](a)) - Number(sortValue[by](b)) : byNumberLoose.compare(text(a), text(b)),
  );
  return dir === "desc" ? ordered.reverse() : ordered;
}
