// The batch grid's menu: one file can be opened, revealed or renamed, several ticked together, and any of them tagged with a prefix or suffix, or deleted.
import { closingItem, separator, submenu, type Submenu } from "../../molecules/menu";
import { openMenuWith } from "../../organisms/menus/context-menu";
import { startMultiRename } from "./batch-multi-rename";
import { hasText, newLine, type Line, type Side } from "./batch-multi-text";
import { renameInPlace } from "./batch-tile-rename";
import { warningConfirmDialog } from "../../organisms/dialogs/info-dialog/info-dialog";
import { reportError, setStatus } from "../../organisms/bars/status-line";
import * as api from "../../../services/ipc/api";
import { batch, replanBatch } from "../../../hooks/automations/batch";
import { quickRename } from "../../../hooks/automations/batch-undo";
import { plural } from "../../../services/plural";
import { inDownloads } from "../../../services/ipc/types";
import { keyOf, state } from "../../../services/store/state";
import { setRowTicked, type BatchRow } from "./batch-row";

// A change on disk is read again by a fresh dry run with the same picks.
async function change(work: () => Promise<unknown>): Promise<void> {
  try {
    await work();
    if (batch) await replanBatch(batch.picks);
  } catch (e) {
    reportError("error", e);
  }
}

// The same "(yy-mm-dd)" the Add date automation writes, in local time; a suffix mirrors its "_" to the front.
const dateText = (ms: number | null | undefined, side: Side): string | null => {
  if (ms === null || ms === undefined) return null;
  const d = new Date(ms);
  const stamp = `(${String(d.getFullYear() % 100).padStart(2, "0")}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")})`;
  return side === "prefix" ? `${stamp}_` : `_${stamp}`;
};

// Opens the chosen names for editing with their text already in; a file without a known date, or that carries it already, is left out.
function affix(scope: HTMLElement, all: string[][], side: Side, source?: "now" | "created" | "modified"): void {
  if (!batch) return;
  const { files, folder, rows } = batch;
  const here = new Set(rows.map((r) => keyOf([...folder, r.file])));
  const now = Date.now();
  const lines: Line[] = [];
  let unknown = 0;
  let dated = 0;
  for (const name of all.filter((parts) => here.has(keyOf(parts))).map((parts) => parts.at(-1) ?? "")) {
    const text = source ? dateText(source === "now" ? now : files.get(name)?.stamps[source], side) : "";
    if (text === null) unknown++;
    else if (text && hasText(name, side, text)) dated++;
    else lines.push(newLine(name, side, text));
  }
  const why = [...(unknown > 0 ? [`${unknown} with no known date`] : []), ...(dated > 0 ? [`${dated} already with that date`] : [])].join(", ");
  if (why) setStatus("warning", `${plural(unknown + dated, "file")} left out: ${why}.`);
  startMultiRename(scope, side, lines);
}

function affixSubmenu(scope: HTMLElement, all: string[][], side: Side, close: () => void): Submenu {
  // The menu hands focus back as it closes, so the names open after that.
  const pick = (label: string, source?: "now" | "created" | "modified") => closingItem(close)(label, true, () => setTimeout(() => affix(scope, all, side, source)));
  const dates = [pick("Current date", "now"), pick("Created date", "created"), pick("Last modified date", "modified")];
  // For a single file, custom text is what Rename already does.
  const choices = all.length > 1 ? [pick("Custom text"), ...dates] : dates;
  const sub = submenu(side === "prefix" ? "Add prefix" : "Add suffix", choices, true);
  // submenu() lays out only its choices, so the divider is slotted into the flyout afterwards.
  if (all.length > 1) dates[0]?.before(separator());
  return sub;
}

export function renameTile(tile: HTMLElement, parts: string[]): void {
  const open = batch;
  const name = parts.at(-1) ?? "";
  if (open) renameInPlace(tile, name, (next) => void quickRename(open, [{ from: name, to: next }]));
}

async function remove(all: string[][]): Promise<void> {
  const what = all.length === 1 ? `"${all[0]?.at(-1) ?? ""}" goes` : `${plural(all.length, "file")} go`;
  if (state.settings.confirmDelete && !(await warningConfirmDialog("Delete", [`${what} to the Recycle Bin`], "Delete", "danger"))) return;
  const downloads = all.filter(inDownloads);
  if (downloads.length > 0) await api.deleteDownloads(downloads);
  for (const parts of all.filter((p) => !inDownloads(p))) await api.deleteFile(parts);
}

export function tileMenu(ev: MouseEvent, scope: HTMLElement, picked: { parts: string[]; row: BatchRow }[], restore: () => void): void {
  ev.preventDefault();
  const [one] = picked;
  if (!one) return;
  openMenuWith(
    (close) => {
      const action = closingItem(close);
      const all = picked.map((p) => p.parts);
      const prefix = affixSubmenu(scope, all, "prefix", close);
      const suffix = affixSubmenu(scope, all, "suffix", close);
      if (picked.length > 1) {
        // The larger side decides: mostly ticked offers Deselect, otherwise Select; a tie selects.
        const live = picked.filter((p) => !p.row.box.disabled);
        const tick = live.filter((p) => p.row.box.checked).length * 2 <= live.length;
        const untick = action(tick ? "Select" : "Deselect", live.length > 0, () =>
          live.forEach((p) => {
            setRowTicked(p.row, tick);
            // The tile, its group box and the header box follow the change event, not the property.
            p.row.box.dispatchEvent(new Event("change"));
          }),
        );
        const del = action("Delete selected", true, () => void change(() => remove(all)));
        return { items: [untick, prefix.trigger, suffix.trigger, del], subs: [prefix, suffix], content: [untick, separator(), prefix.element, suffix.element, separator(), del] };
      }
      const open = action("Open", true, () => void api.openNode(one.parts).catch((e: unknown) => reportError("error", e)));
      const reveal = action("Open folder location", true, () => void api.revealNode(one.parts).catch((e: unknown) => reportError("error", e)));
      // The menu hands focus back to the tile as it closes, so the editor opens after that or it would close at once.
      const renameItem = action("Rename", true, () =>
        setTimeout(() => {
          const tile = document.querySelector<HTMLElement>(`.batch-tile[data-key="${CSS.escape(keyOf(one.parts))}"]`);
          if (tile) renameTile(tile, one.parts);
        }),
      );
      const del = action("Delete", true, () => void change(() => remove(all)));
      return { items: [open, reveal, renameItem, prefix.trigger, suffix.trigger, del], subs: [prefix, suffix], content: [open, reveal, separator(), renameItem, prefix.element, suffix.element, separator(), del] };
    },
    picked.length > 1 ? `${picked.length} files` : one.row.file.file,
    ev.clientX,
    ev.clientY,
    restore,
  );
}
