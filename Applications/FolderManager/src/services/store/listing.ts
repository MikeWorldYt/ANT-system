// A big folder paints its rows as they arrive; the partial rows live here, so the tree only ever holds complete levels.
import { streamChildren } from "../ipc/api";
import { keyOf, notify } from "./state";
import type { TreeNode } from "../ipc/types";

// A folder read within this long paints once, complete, with no loading state in between.
const FIRST_PAINT_MS = 50;
// Every repaint rebuilds the whole list, so later batches are gathered for this long first.
const REPAINT_MS = 150;

class ListingCancelled extends Error {}

export const isCancelledListing = (e: unknown): boolean => e instanceof ListingCancelled;

interface Listing {
  done: Promise<TreeNode[]>;
  cancel(): void;
  // Null until the first paint.
  rows: TreeNode[] | null;
}

const listings = new Map<string, Listing>();

export const isListing = (key: string): boolean => listings.has(key);

export const partialRows = (key: string): TreeNode[] | undefined => listings.get(key)?.rows ?? undefined;

// Two readers of one folder share its listing; onRows hears each paint of the one that started it.
export function listLevel(parts: string[], onRows?: (rows: TreeNode[]) => void): Promise<TreeNode[]> {
  const key = keyOf(parts);
  const running = listings.get(key);
  if (running) return running.done;
  const got: TreeNode[] = [];
  let timer: number | undefined;
  const paint = (): void => {
    timer = undefined;
    listing.rows = [...got];
    onRows?.(listing.rows);
    notify();
  };
  const stream = streamChildren(parts, (nodes) => {
    got.push(...nodes);
    if (listing.rows !== null && timer === undefined) timer = window.setTimeout(paint, REPAINT_MS);
  });
  const settle = (): void => {
    window.clearTimeout(timer);
    if (listings.get(key) === listing) listings.delete(key);
  };
  const done = stream.done.then(
    (nodes) => {
      settle();
      if (nodes === null) throw new ListingCancelled(`Listing of ${key} cancelled`);
      return nodes;
    },
    (e: unknown) => {
      settle();
      throw e;
    },
  );
  const listing: Listing = { done, cancel: stream.cancel, rows: null };
  listings.set(key, listing);
  timer = window.setTimeout(paint, FIRST_PAINT_MS);
  return done;
}

// A tab left while it loads drops its listings, so a slow folder never holds the next tab and its rows never land there.
export function cancelListings(): boolean {
  const any = listings.size > 0;
  for (const listing of listings.values()) listing.cancel();
  // Cleared at once, so the next tab reading the same folder starts its own listing instead of sharing the cancelled one.
  listings.clear();
  return any;
}
