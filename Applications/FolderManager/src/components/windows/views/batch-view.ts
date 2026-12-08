// Batch mode list: each file of the review folder as it reads now and as the ticked automations would leave it, like a diff.
import { el } from "../../dom";
import { checkbox } from "../../atoms/checkbox";
import { iconButton } from "../../atoms/icon-button";
import { guiIcon } from "../../atoms/gui-icons";
import { kindIcon } from "../../atoms/icons";
import { nodeToggle } from "../../atoms/node-toggle";
import { batch, closeBatch } from "../../../hooks/automations/batch";
import { batchGroups, canRename, groupKey, groupTitle, type BatchGroup } from "../../../hooks/automations/batch-groups";
import { keyOf, select, state } from "../../../services/store/state";
import { batchRow, setRowTicked } from "./batch-row";
import { groupMenu } from "./batch-group-menu";
import { groupEditor, type GroupEditor } from "./batch-group-rename";
import { isMenuKey } from "../../organisms/menus/context-menu";
import { followMultiRename } from "./batch-multi-rename";
import { batchTiles, forgetTiles, tileViews } from "./batch-tiles";
import { plainDetailsHeader } from "./details-cells";
import { installMarquee } from "../../../hooks/marquee";
import { currentSplit, focusPane, paneLocation, paneOn } from "../../../hooks/split";
import { inDownloads, type PlannedFile } from "../../../services/ipc/types";
import { searchTerm } from "../../../services/store/advanced-search";
import type { BatchRow } from "./batch-row";

// In Grid the group's files are one row of tiles; in List one row each.
function groupBody(group: BatchGroup, files: BatchRow[], collapsed: Set<string>, onToggle: () => void, editor: GroupEditor, content: HTMLTableRowElement[]): HTMLTableSectionElement {
  const { key, fresh } = group;
  const project = groupTitle(group);
  const box = checkbox({ "aria-label": `All files moving to ${project}` });
  const shut = collapsed.has(key);
  const toggle = nodeToggle(`${shut ? "Show" : "Hide"} the files of ${project}`, !shut, guiIcon(shut ? "chevronRight" : "chevronDown"));
  toggle.classList.add("batch-group-toggle");
  // Unlike in the views, no row holds the keyboard here, so the toggle is its own tab stop.
  toggle.tabIndex = 0;
  const flip = (): void => {
    if (shut) collapsed.delete(key);
    else collapsed.add(key);
    onToggle();
  };
  toggle.addEventListener("click", flip);
  const menu = (x: number, y: number): void => groupMenu({ group, rows: files, editor, shut, flip }, x, y);
  toggle.addEventListener("keydown", (ev) => {
    if (isMenuKey(ev) || ev.key === "F2") {
      ev.preventDefault();
      ev.stopPropagation();
      const at = toggle.getBoundingClientRect();
      if (ev.key !== "F2") menu(at.left, at.bottom);
      else if (canRename(group)) editor.start(group);
      return;
    }
    if (ev.key !== "Enter" && ev.key !== " ") return;
    ev.preventDefault();
    flip();
  });
  const sync = (): void => {
    const on = files.filter((r) => r.box.checked).length;
    box.checked = on === files.length;
    box.indeterminate = on > 0 && on < files.length;
  };
  box.addEventListener("change", () => {
    for (const r of files) setRowTicked(r, box.checked);
    sync();
  });
  for (const r of files) r.box.addEventListener("change", sync);
  sync();
  const label = el("span", { class: "batch-group-name" }, `${group.lead}${group.name}${group.tail}`);
  editor.adopt(group, label);
  const header = el(
    "tr",
    { class: "batch-group", "data-group": key },
    el("td", { class: "batch-check" }, box),
    el("th", { scope: "rowgroup", colspan: "2" }, el("span", { class: "batch-group-head" }, kindIcon(group.target ? "lnk" : group.project === null ? "folder" : "wkb"), ...(fresh ? [el("span", { class: "batch-new", title: "Does not exist yet; the run creates it" }, guiIcon("sparkle"))] : []), label, toggle)),
  );
  header.addEventListener("dblclick", (ev) => {
    if (ev.target instanceof Element && !ev.target.closest("input, .batch-group-toggle")) flip();
  });
  header.addEventListener("contextmenu", (ev) => {
    ev.preventDefault();
    ev.stopPropagation();
    // The menu key is answered by the toggle, so only a real right click opens it here.
    if (ev.button === 2) menu(ev.clientX, ev.clientY);
  });
  for (const tr of content) tr.hidden = shut;
  const gap = el("tr", { class: "batch-gap", "aria-hidden": "true" }, el("td", { colspan: "3" }));
  return el("tbody", { class: shut ? "batch-box shut" : "batch-box", ...(group.project !== null ? { "data-project": group.project, "data-home": key } : group.entry ? { "data-entry": group.entry, "data-home": key } : {}) }, header, ...content, gap);
}

// The other pane shows the batch too while it stands in the batch folder, so a split opens on both; browsing away frees it.
function inBatchFolder(onRight: boolean): boolean {
  if (!batch) return false;
  const { key, virtual } = paneLocation(onRight);
  const folder = keyOf(batch.folder);
  if (key === null) return virtual === "downloads" && inDownloads(batch.folder) && batch.folder.length === 1;
  return key === folder || key.startsWith(`${folder}/`);
}

// One view per pane: `right` says which pane it stands in for.
export function createBatchView(host: HTMLElement, right: boolean): { element: HTMLElement; render(): void } {
  const activeView = (): string => paneOn(right)?.views.current().id ?? "list";
  const all = checkbox({ "aria-label": "Tick every file that changes" });
  let rows: BatchRow[] = [];
  const syncAll = (): void => {
    const live = rows.filter((r) => !r.box.disabled);
    const on = live.filter((r) => r.box.checked).length;
    all.checked = live.length > 0 && on === live.length;
    all.indeterminate = on > 0 && on < live.length;
  };
  all.addEventListener("change", () => {
    for (const r of rows) if (!r.box.disabled) setRowTicked(r, all.checked);
    render();
  });
  const currentHead = el("th", { scope: "col" }, "Current");
  const afterHead = el("th", { scope: "col" }, "After");
  const checkCell = el("th", { scope: "col", class: "batch-check" }, all);
  const head = el("thead", {}, el("tr", {}, checkCell, currentHead, afterHead));
  const table = el("table", { class: "batch-table batch-head" }, head);
  // The bar is always there; tiled views have no column titles, so tick-all moves up to it and the title row goes.
  const barLead = el("span", { class: "batch-bar-lead" });
  const bar = el("div", { class: "batch-bar" }, barLead, el("span", { class: "batch-bar-title" }, "BATCH MODE"), el("span", { class: "batch-bar-end" }, iconButton("Close batch (Esc)", "close", closeBatch)));
  const scroll = el("div", { class: "batch-scroll" }, table);
  // In Grid a press on empty space draws a band that selects the tiles it touches, as the views do.
  installMarquee(scroll);
  const element = el("section", { class: "batch", "aria-label": "Batch mode" }, bar, scroll);
  element.hidden = true;
  // A press in the batch focuses its pane, so a selection made here never lands in the other pane.
  element.addEventListener("pointerdown", () => focusPane(right), { capture: true });
  // Group headers stick right under the column headers, whose height follows the font and is unknown while hidden.
  new ResizeObserver(() => scroll.style.setProperty("--batch-head-h", `${Math.max(0, Math.floor(head.getBoundingClientRect().height) - 1)}px`)).observe(head);
  // Which groups are folded survives the re-renders a new dry run brings.
  const collapsed = new Set<string>();
  const editor = groupEditor(scroll);

  function render(): void {
    host.hidden = batch === null && (state.virtual === "board" || (state.virtual === "search" && !searchTerm()));
    // The batch stands in for its own pane, and for the other one while that one stays in the batch folder.
    const pane = paneOn(right);
    const own = batch !== null && (batch.right && currentSplit() !== null) === right;
    const open = pane !== null && batch !== null && (own || inBatchFolder(right));
    element.hidden = !open;
    pane?.host.classList.toggle("batch-covered", open);
    if (pane && open) {
      if (element.previousElementSibling !== pane.host) pane.host.after(element);
      element.style.flex = pane.host.style.flex;
    }
    if (!batch || !open) return followMultiRename(scroll, null);
    const loose: BatchRow[] = [];
    const byFile = new Map<PlannedFile, BatchRow>();
    rows = [];
    for (const file of batch.rows) {
      const grouped = groupKey(file) !== null;
      const row = batchRow(file, grouped);
      rows.push(row);
      row.box.addEventListener("change", syncAll);
      const parts = [...batch.folder, file.file];
      row.tr.classList.toggle("selected", state.selectedKey === keyOf(parts));
      // A click beside the checkbox shows the file's details, as selecting it in a view does.
      row.tr.addEventListener("click", (ev) => {
        if (!(ev.target instanceof HTMLInputElement)) select(parts);
      });
      byFile.set(file, row);
      if (!grouped) loose.push(row);
    }
    // Inside a group the rows follow their new names, so files that end under the same topic sit together.
    const byName = (a: BatchRow, b: BatchRow): number => a.file.name.localeCompare(b.file.name, undefined, { numeric: true, sensitivity: "base" });
    // Tiled views show only the names files will get, so the column titles go.
    const view = activeView();
    const tiled = tileViews.includes(view);
    forgetTiles();
    table.hidden = tiled;
    (tiled ? barLead : checkCell).append(all);
    const content = (files: BatchRow[]): HTMLTableRowElement[] => (tiled ? [batchTiles(files, batch?.folder ?? [], view)] : files.map((r) => r.tr));
    // The open name field moves from the old headers to the new ones, so the whole rebuild goes through the editor.
    editor.redraw(() => {
      const boxes = batchGroups(batch?.rows ?? []).map((group) => {
        const files = group.files.flatMap((f) => byFile.get(f) ?? []).sort(byName);
        return groupBody(group, files, collapsed, render, editor, content(files));
      });
      const sections = [...boxes, ...(loose.length > 0 ? [el("tbody", { class: "batch-loose", "data-home": "" }, ...content(loose))] : [])];
      for (const section of sections) section.querySelector(".batch-group input")?.addEventListener("change", syncAll);
      // One table per section, because a sticky group header only lets go at the end of its own table.
      const tables = sections.map((section) => el("table", { class: "batch-table" }, section));
      const lead = view === "details" ? [plainDetailsHeader()] : [];
      scroll.replaceChildren(table, ...lead, ...tables);
    });
    syncAll();
    followMultiRename(scroll, view);
  }

  return { element, render };
}
