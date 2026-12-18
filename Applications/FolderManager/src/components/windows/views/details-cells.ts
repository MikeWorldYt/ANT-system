// The Details view's columns beside each name, under a header that sorts, resizes and picks them as Explorer's does.
import { el } from "../../dom";
import { keyOf, notify, setColumnSort, sortOf } from "../../../services/store/state";
import { folderSizeOf } from "../../../services/store/folder-size";
import { fileTypeName, ownersOf, statusLabel, typeName } from "../../../services/store/node-info";
import { COLUMNS, isShown, MIN_WIDTH, moveColumn, onColumnsChange, setWidths, shownColumns, toggleColumn, widthOf, type ColumnDef, type ColumnId } from "../../../services/store/details-columns";
import { closingItem, menuItem, separator } from "../../molecules/menu";
import { isMenuKey, openMenuWith } from "../../organisms/menus/context-menu";
import type { TreeNode } from "../../../services/ipc/types";

// A folder shows its storage type, as the side panel does; one with no type is a plain folder.
export const fileKind = (n: TreeNode): string => (n.file ? fileTypeName(n.name) : n.nodeType ? typeName(n) : "Folder");

const stamp = (ms: number | null): string => (ms === null ? "" : new Date(ms).toLocaleString(undefined, { dateStyle: "short", timeStyle: "short" }));

// KB rounds up so a tiny file never reads as 0; decimals use a comma, as the user reads them.
export const formatSize = (bytes: number | null): string => {
  if (bytes === null) return "";
  const kb = Math.max(1, Math.ceil(bytes / 1024));
  if (kb < 1024) return `${kb.toLocaleString("es")} KB`;
  let value = kb / 1024, unit = 0;
  while (value >= 1024 && unit < 2) { value /= 1024; unit++; }
  return `${value.toLocaleString("es", { maximumFractionDigits: 1 })} ${["MB", "GB", "TB"][unit]}`;
};

const VALUES: Record<Exclude<ColumnId, "name">, (n: TreeNode) => string> = {
  modified: (n) => stamp(n.stamps.modified),
  type: fileKind,
  size: (n) => formatSize(n.stamps.size ?? folderSizeOf(keyOf(n.relParts))),
  created: (n) => stamp(n.stamps.created),
  status: (n) => (n.status ? statusLabel(n.status) : ""),
  owner: (n) => (n.file ? "" : ownersOf(n).join(", ")),
};

const cellClass = (id: ColumnId) => `detail-cell detail-${id}`;

// Only the Details grid's cells are grid cells; the batch lays the same cells out in its own tables.
const bodyCell = (id: ColumnId, text: string, grid: boolean): HTMLElement => el("span", grid ? { class: cellClass(id), role: "gridcell" } : { class: cellClass(id) }, text);

export const detailCells = (n: TreeNode, grid = false): HTMLElement[] => shownColumns().flatMap((c) => (c.id === "name" ? [] : [bodyCell(c.id, VALUES[c.id](n), grid)]));

// A root entry is no folder on disk, so it only fills the Type column.
export const entryCells = (type: string): HTMLElement[] => shownColumns().flatMap((c) => (c.id === "name" ? [] : [bodyCell(c.id, c.id === "type" ? type : "", true)]));

// One column template shared by the header and every row, which line up on it as the columns of a sheet.
export const detailTemplate = (folder: string, over?: { id: ColumnId; width: number }): string => shownColumns().map((c) => `${over?.id === c.id ? over.width : widthOf(folder, c.id)}px`).join(" ");

// The batch lays its rows out in tables, so it sizes each cell from its own variable instead.
const BATCH = "::batch";
function applyWidths(over?: { id: ColumnId; width: number }): void {
  const root = document.documentElement.style;
  for (const c of COLUMNS) root.setProperty(`--col-${c.id}`, `${over?.id === c.id ? over.width : widthOf(BATCH, c.id)}px`);
}
applyWidths();
onColumnsChange(() => {
  applyWidths();
  notify();
});

// The widest content a column holds right now, as Explorer measures for "Size column to fit"; a range reads text past a cut box.
function contentWidth(from: Node, to: Node | null): number {
  const r = document.createRange();
  r.setStartBefore(from);
  if (to) r.setEndBefore(to);
  else if (from.parentNode) r.setEnd(from.parentNode, from.parentNode.childNodes.length);
  return r.getBoundingClientRect().width;
}

function fitWidth(host: Element, id: ColumnId): number {
  const rows = [...host.querySelectorAll<HTMLElement>(id === "name" ? ".grid-item .detail-lead" : `.grid-item .detail-${id}, .batch-tile .detail-${id}`)];
  const head = host.querySelector<HTMLElement>(`.details-head .detail-${id}`);
  const title = head?.querySelector<HTMLElement>(".detail-sort") ?? head;
  // The name box stretches over its whole column, so a name is measured from the row's start to the end of its text.
  const nameEnd = (c: HTMLElement): number => {
    const text = c.querySelector(".name-text");
    if (!text) return 0;
    const r = document.createRange();
    r.selectNodeContents(text);
    return r.getBoundingClientRect().right - c.getBoundingClientRect().left;
  };
  const widths = rows.map((c) => (id === "name" ? nameEnd(c) : c.firstChild ? contentWidth(c.firstChild, null) : 0));
  if (title?.firstChild) widths.push(contentWidth(title.firstChild, title === head ? head.querySelector(".detail-grip") : null));
  return Math.ceil(Math.max(MIN_WIDTH, ...widths)) + 6;
}

// The header is rebuilt by every change to its columns, so a keyboard user's focus is put back on the control it left.
let regain: { folder: string; stop: string } | null = null;

// `stop` names the header control a keyboard user opened the menu from; a pointer leaves it null.
function columnMenu(spot: { x: number; y: number }, host: Element, folder: string, at: ColumnDef | null, restore: () => void, stop: string | null): void {
  const keep = (): void => {
    regain = stop === null ? null : { folder, stop };
  };
  openMenuWith(
    (close) => {
      const item = closingItem(close);
      const fit = item("Size column to fit", at !== null, () => {
        keep();
        if (at) setWidths(folder, { [at.id]: fitWidth(host, at.id) });
      });
      const fitAll = item("Size all columns to fit", true, () => {
        keep();
        setWidths(folder, Object.fromEntries(shownColumns().map((c) => [c.id, fitWidth(host, c.id)])));
      });
      const toggles = COLUMNS.map((c) => menuItem(c.label, "menuitemcheckbox", c.id !== "name", () => {
        close();
        keep();
        toggleColumn(c.id);
      }, "ctx-item ctx-check", isShown(c.id)));
      const items = [fit, fitAll, ...toggles];
      return { items, subs: [], content: [el("div", { class: "ctx-group", role: "group" }, fit, fitAll, separator(), ...toggles)] };
    },
    "Details columns",
    spot.x,
    spot.y,
    restore,
  );
}

const STEP = 10;
const BIG_STEP = 40;
const MAX_WIDTH = 1200;
const clampWidth = (w: number): number => Math.min(MAX_WIDTH, Math.max(MIN_WIDTH, Math.round(w)));

// Dragging the right edge sizes the column; a double click there fits it to its contents, and the arrows and Enter do the same from the keyboard.
function resizer(c: ColumnDef, cell: HTMLElement, folder: string): HTMLElement {
  const width = clampWidth(widthOf(folder, c.id));
  const grip = el("span", {
    class: "detail-grip",
    role: "separator",
    "aria-orientation": "vertical",
    tabindex: "0",
    "aria-label": `Resize ${c.label} column`,
    "aria-valuemin": String(MIN_WIDTH),
    "aria-valuemax": String(MAX_WIDTH),
    "aria-valuenow": String(width),
    "aria-valuetext": `${width} pixels`,
    "data-stop": `grip-${c.id}`,
  });
  grip.addEventListener("keydown", (ev) => {
    if (ev.ctrlKey || ev.altKey || ev.metaKey) return;
    const step = ev.shiftKey ? BIG_STEP : STEP;
    const now = clampWidth(widthOf(folder, c.id));
    const host = cell.closest(".grid, .batch-scroll");
    let next: number;
    if (ev.key === "ArrowLeft") next = now - step;
    else if (ev.key === "ArrowRight") next = now + step;
    else if ((ev.key === "Enter" || ev.key === "Home") && host) next = fitWidth(host, c.id);
    else return;
    ev.preventDefault();
    ev.stopPropagation();
    regain = { folder, stop: `grip-${c.id}` };
    setWidths(folder, { [c.id]: clampWidth(next) });
  });
  grip.addEventListener("click", (ev) => ev.stopPropagation());
  grip.addEventListener("pointerdown", (ev) => {
    if (ev.button !== 0) return;
    ev.preventDefault();
    ev.stopPropagation();
    grip.setPointerCapture(ev.pointerId);
    const left = cell.getBoundingClientRect().left;
    let next = cell.getBoundingClientRect().width;
    const move = (e: PointerEvent): void => {
      next = Math.max(MIN_WIDTH, e.clientX - left);
      const over = { id: c.id, width: next };
      if (folder === BATCH) applyWidths(over);
      else cell.closest<HTMLElement>(".grid")?.style.setProperty("--detail-cols", detailTemplate(folder, over));
    };
    grip.addEventListener("pointermove", move);
    grip.addEventListener("lostpointercapture", () => {
      grip.removeEventListener("pointermove", move);
      setWidths(folder, { [c.id]: next });
    }, { once: true });
  });
  grip.addEventListener("dblclick", (ev) => {
    ev.stopPropagation();
    const host = cell.closest(".grid, .batch-scroll");
    if (host) setWidths(folder, { [c.id]: fitWidth(host, c.id) });
  });
  return grip;
}

// Dragging a header past a few pixels moves its column, as in Explorer; the click that ends the drag must not sort.
function reorderer(c: ColumnDef, cell: HTMLElement, head: HTMLElement): void {
  if (c.id === "name") return;
  cell.addEventListener("pointerdown", (ev) => {
    if (ev.button !== 0) return;
    const startX = ev.clientX;
    let dragging = false;
    let before: ColumnId | null = null;
    const others = (): HTMLElement[] => [...head.children].filter((x): x is HTMLElement => x instanceof HTMLElement && x !== cell);
    const clear = (): void => others().forEach((x) => x.classList.remove("drop-before", "drop-after"));
    const move = (e: PointerEvent): void => {
      if (!dragging && Math.abs(e.clientX - startX) < 5) return;
      if (!dragging) {
        dragging = true;
        cell.setPointerCapture(e.pointerId);
        cell.classList.add("dragging");
      }
      clear();
      const cols = shownColumns().filter((x) => x.id !== c.id);
      const cells = others();
      const i = cells.findIndex((x) => e.clientX < x.getBoundingClientRect().left + x.getBoundingClientRect().width / 2);
      const slot = Math.max(1, i < 0 ? cells.length : i);
      before = cols[slot]?.id ?? null;
      if (slot < cells.length) cells[slot]?.classList.add("drop-before");
      else cells[cells.length - 1]?.classList.add("drop-after");
    };
    const end = (): void => {
      cell.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", end);
      clear();
      cell.classList.remove("dragging");
      if (!dragging) return;
      cell.addEventListener("click", (e) => e.stopImmediatePropagation(), { capture: true, once: true });
      moveColumn(c.id, before);
    };
    cell.addEventListener("pointermove", move);
    window.addEventListener("pointerup", end);
  });
}

// Keys the header handles or must keep from the list, whose own arrows would move the selection under them.
const HEAD_KEYS = new Set(["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown", "Home", "End", "Enter", "F2"]);

// `semantic` makes it the grid's header row; the batch lists tables, so its header stays a plain strip.
function header(folder: string, cells: (c: ColumnDef) => HTMLElement, semantic: boolean): HTMLElement {
  const head = el("div", { class: "details-head", role: semantic ? "row" : "presentation" });
  const host = (): Element => head.closest(".grid, .batch-scroll") ?? head;
  head.append(...shownColumns().map((c) => {
    const cell = cells(c);
    cell.dataset.col = c.id;
    if (semantic) {
      cell.setAttribute("role", "columnheader");
      // Its own name, so the resize handle inside is not read as part of the title.
      cell.setAttribute("aria-label", c.label);
    }
    cell.append(resizer(c, cell, folder));
    reorderer(c, cell, head);
    cell.addEventListener("contextmenu", (ev) => {
      ev.preventDefault();
      ev.stopPropagation();
      // Keyboard-originated contextmenu events carry button 0 and are handled on keydown.
      if (ev.button === 2) columnMenu({ x: ev.clientX, y: ev.clientY }, host(), folder, c, () => undefined, null);
    });
    return cell;
  }));
  head.addEventListener("contextmenu", (ev) => {
    ev.preventDefault();
    ev.stopPropagation();
    if (ev.button === 2) columnMenu({ x: ev.clientX, y: ev.clientY }, host(), folder, null, () => undefined, null);
  });
  head.addEventListener("keydown", (ev) => {
    if (ev.ctrlKey || ev.altKey || ev.metaKey || !(ev.target instanceof HTMLElement)) return;
    if (isMenuKey(ev)) {
      ev.preventDefault();
      ev.stopPropagation();
      const origin = ev.target;
      const r = origin.getBoundingClientRect();
      const col = COLUMNS.find((x) => x.id === origin.closest<HTMLElement>(".detail-cell")?.dataset.col) ?? null;
      columnMenu({ x: r.left, y: r.bottom }, host(), folder, col, () => origin.isConnected && origin.focus(), origin.dataset.stop ?? null);
    } else if (HEAD_KEYS.has(ev.key)) ev.stopPropagation();
  });
  const want = regain?.folder === folder ? regain.stop : null;
  if (want !== null) {
    regain = null;
    const place = (): boolean => {
      if (!head.isConnected) return false;
      head.querySelector<HTMLElement>(`[data-stop="${want}"]`)?.focus({ preventScroll: true });
      return true;
    };
    // The view mounts the new header and takes the focus in the same frame, so this waits for it to finish.
    queueMicrotask(() => place() || void requestAnimationFrame(place));
  }
  return head;
}

const headCell = (c: ColumnDef, ...inner: (Node | string)[]): HTMLElement => el("span", { class: cellClass(c.id) }, ...inner);

// The batch lists a dry run, not a folder, so its header names the columns without sorting by them.
export const plainDetailsHeader = (): HTMLElement => header(BATCH, (c) => headCell(c, c.label), false);

export function detailsHeader(columnKey: string): HTMLElement {
  const { by, dir } = sortOf(columnKey);
  return header(columnKey, (c) => {
    if (!c.sort) return headCell(c, c.label);
    const key = c.sort;
    const on = by === key;
    const arrow = on ? [el("span", { "aria-hidden": "true" }, dir === "asc" ? " ↑" : " ↓")] : [];
    const button = el("button", { type: "button", class: "detail-sort", "data-stop": `sort-${c.id}` }, c.label, ...arrow);
    // A second click on the sorted column flips its direction, as in Explorer.
    button.addEventListener("click", (ev) => {
      if (ev.detail === 0) regain = { folder: columnKey, stop: `sort-${c.id}` };
      setColumnSort(columnKey, on ? { dir: dir === "asc" ? "desc" : "asc" } : { by: key, dir: "asc" });
    });
    const cell = headCell(c, button);
    cell.setAttribute("aria-sort", on ? (dir === "asc" ? "ascending" : "descending") : "none");
    return cell;
  }, true);
}
