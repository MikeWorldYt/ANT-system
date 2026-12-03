// Asks the backend for the totals of the folders a Details listing shows and paints them as they arrive.
import * as api from "../services/ipc/api";
import { onFolderSize } from "../services/ipc/events";
import { forgetAsked, needSizes, stillAsked, storeSize } from "../services/store/folder-size";
import { keyOf, notify, sortOf } from "../services/store/state";
import { formatSize } from "../components/windows/views/details-cells";
import { reportError } from "../components/organisms/bars/status-line";
import type { TreeNode } from "../services/ipc/types";

let listening: Promise<unknown> | null = null;
let repaint = 0;
let call = 0;
// Asked of the backend and not answered yet; a newer call stops the older one, so these ride along with it.
let pending = new Set<string>();
// Size cells by row key, read from the DOM once per render; a row built later reads its total from the store.
let cells: Map<string, HTMLElement[]> | null = null;

function cellsFor(key: string): HTMLElement[] {
  if (!cells) {
    cells = new Map();
    for (const cell of document.querySelectorAll<HTMLElement>(".grid-item .detail-size")) {
      const k = cell.parentElement?.dataset.key;
      if (k !== undefined) cells.set(k, [...(cells.get(k) ?? []), cell]);
    }
  }
  return cells.get(key) ?? [];
}

// A size column sorted by size needs a new order; otherwise only the cell changes.
function arrived(relParts: string[], bytes: number): void {
  const key = keyOf(relParts);
  storeSize(key, bytes);
  pending.delete(key);
  for (const cell of cellsFor(key)) if (cell.isConnected) cell.textContent = formatSize(bytes);
  if (sortOf(keyOf(relParts.slice(0, -1))).by !== "size" || repaint) return;
  repaint = window.setTimeout(() => {
    repaint = 0;
    notify();
  }, 250);
}

// One batched call per listing; the listener is attached first so no answer is missed.
export function requestFolderSizes(nodes: TreeNode[]): void {
  cells = null;
  const need = needSizes(nodes.filter((n) => !n.file).map((n) => keyOf(n.relParts)));
  if (need.length === 0) return;
  const keys = [...need, ...stillAsked([...pending])];
  pending = new Set(keys);
  const mine = ++call;
  listening ??= onFolderSize(arrived);
  listening
    .then(() => api.folderSizes(keys.map((k) => k.split("/"))))
    .then(() => {
      // The newest call ran to its end, so what it left unanswered cannot be resolved.
      if (mine === call) pending.clear();
    })
    .catch((e) => {
      forgetAsked(keys);
      pending.clear();
      reportError("warning", e, "Folder sizes");
    });
}
