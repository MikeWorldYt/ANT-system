// A folder of thousands keeps only the rows in view, and a few around them, in the page, so a repaint builds tens of items instead of thousands.
import { el } from "../../dom";

// Below this every item is built, as always; from it on only the visible rows are.
export const WINDOW_FROM = 300;
// Rows kept built above and below the view, so a short scroll shows rows that are already there.
const BUFFER_ROWS = 6;
// Built before the layout is known, enough to fill any view and measure the rows.
const FIRST_GUESS = 120;

export interface Metrics {
  perRow: number;
  rowHeight: number;
  gap: number;
  // Where the first item starts inside the scrolled content, below any header.
  base: number;
}

export interface Layout {
  total: number;
  build: (index: number) => HTMLElement;
  head: Element[];
  tail: Element[];
}

export interface GridWindow {
  paint(layout: Layout, scrollTop: number): void;
  isOn(): boolean;
  off(): void;
  range(): { start: number; end: number };
  perRow(): number;
  // Scrolls the item's row into view and builds it, so it can be focused or marked.
  reveal(index: number, block: "nearest" | "center"): void;
  metrics(): Metrics | null;
  // Frees a window whose root is dropped, as the columns view rebuilds its columns on each render.
  stop(): void;
}

const topIn = (root: HTMLElement, item: Element): number => item.getBoundingClientRect().top - root.getBoundingClientRect().top + root.scrollTop;

// `seed` carries the measures of a window this one replaces, so its first paint needs no guess.
export function createGridWindow(root: HTMLElement, seed: Metrics | null = null): GridWindow {
  let layout: Layout | null = null;
  let metrics: Metrics | null = seed;
  let start = 0;
  let end = 0;
  let frame: number | undefined;
  let size = "";

  function spacer(height: number): HTMLElement {
    const box = el("div", { class: "grid-spacer", "aria-hidden": "true" });
    box.style.height = `${Math.max(0, height)}px`;
    return box;
  }

  function sliceAt(scrollTop: number): { start: number; end: number; before: number; after: number } {
    const total = layout?.total ?? 0;
    if (!metrics) return { start: 0, end: Math.min(total, FIRST_GUESS), before: 0, after: 0 };
    const { perRow, rowHeight, base } = metrics;
    const rows = Math.ceil(total / perRow);
    const first = Math.min(rows, Math.max(0, Math.floor((scrollTop - base) / rowHeight) - BUFFER_ROWS));
    const last = Math.min(rows, Math.max(first, Math.ceil((scrollTop - base + root.clientHeight) / rowHeight) + BUFFER_ROWS));
    return { start: first * perRow, end: Math.min(total, last * perRow), before: first * rowHeight, after: (rows - last) * rowHeight };
  }

  // Read from the rows just laid out; the row height is the average step between rows, as tiles with longer names are taller.
  function measure(items: HTMLElement[], before: number): Metrics | null {
    const first = items[0];
    if (!first) return metrics;
    const top = topIn(root, first);
    const tops = items.map((i) => topIn(root, i));
    const wrap = tops.findIndex((t) => Math.abs(t - top) > 1);
    const perRow = wrap < 0 ? items.length : wrap;
    const rows = Math.ceil(items.length / perRow);
    const gap = parseFloat(getComputedStyle(root).rowGap) || 0;
    const lastTop = tops[(rows - 1) * perRow] ?? top;
    const rowHeight = rows > 1 ? (lastTop - top) / (rows - 1) : first.offsetHeight + gap;
    return { perRow, rowHeight: Math.max(1, rowHeight), gap, base: top - before };
  }

  // A second pass runs at most once, when the first showed the guessed layout was off.
  function draw(scrollTop: number, settle = true): void {
    if (!layout) return;
    const slice = sliceAt(scrollTop);
    const items: HTMLElement[] = [];
    for (let i = slice.start; i < slice.end; i++) items.push(layout.build(i));
    const gap = metrics?.gap ?? 0;
    const focused = root.contains(document.activeElement) && document.activeElement !== root;
    // A spacer and the gap after or before it together stand for the rows it replaces.
    root.replaceChildren(...layout.head, ...(slice.before > 0 ? [spacer(slice.before - gap)] : []), ...items, ...(slice.after > 0 ? [spacer(slice.after - gap)] : []), ...layout.tail);
    root.scrollTop = scrollTop;
    // A focused row scrolled out goes with the rebuilt rows, so a focusable list takes the focus and keeps its keys.
    if (focused && !root.contains(document.activeElement)) root.focus({ preventScroll: true });
    [start, end] = [slice.start, slice.end];
    const fresh = measure(items, slice.before);
    const changed = fresh !== null && (metrics === null || fresh.perRow !== metrics.perRow || Math.abs(fresh.rowHeight - metrics.rowHeight) > 1 || Math.abs(fresh.base - metrics.base) > 1);
    metrics = fresh;
    size = `${root.clientWidth}x${root.clientHeight}`;
    if (changed && settle) draw(scrollTop, false);
  }

  function onScroll(): void {
    if (!layout || frame !== undefined) return;
    frame = requestAnimationFrame(() => {
      frame = undefined;
      const next = sliceAt(root.scrollTop);
      if (next.start !== start || next.end !== end) draw(root.scrollTop);
    });
  }

  root.addEventListener("scroll", onScroll, { passive: true });
  // A new width can change how many tiles fit a row; the first report after a paint is the size it was drawn at.
  const resized = new ResizeObserver(() => {
    const next = `${root.clientWidth}x${root.clientHeight}`;
    if (!layout || next === size) return;
    metrics = null;
    draw(root.scrollTop);
  });
  resized.observe(root);

  return {
    paint(next, scrollTop) {
      layout = next;
      draw(scrollTop);
    },
    isOn: () => layout !== null,
    off() {
      layout = null;
      metrics = null;
    },
    range: () => ({ start, end }),
    perRow: () => metrics?.perRow ?? 1,
    reveal(index, block) {
      if (!layout || !metrics || index < 0) return;
      const rowTop = metrics.base + Math.floor(index / metrics.perRow) * metrics.rowHeight;
      const view = root.clientHeight;
      const inView = rowTop >= root.scrollTop && rowTop + metrics.rowHeight <= root.scrollTop + view;
      if (block === "nearest" && inView) return;
      const target = block === "center" ? rowTop - (view - metrics.rowHeight) / 2 : rowTop < root.scrollTop ? rowTop : rowTop + metrics.rowHeight - view;
      draw(Math.max(0, target));
    },
    metrics: () => metrics,
    stop() {
      layout = null;
      root.removeEventListener("scroll", onScroll);
      resized.disconnect();
      if (frame !== undefined) cancelAnimationFrame(frame);
      frame = undefined;
    },
  };
}
