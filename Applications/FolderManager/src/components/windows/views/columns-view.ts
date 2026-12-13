// Columns view: one column per depth of the selected path, children of an opened selection in the next one.
import { folderContextMenu, menuKey, nodeContextMenu } from "../../organisms/menus/context-menu";
import { el } from "../../dom";
import { guiIcon } from "../../atoms/gui-icons";
import { folderIcon } from "../../atoms/icons";
import { fileThumb } from "../../atoms/thumb";
import { statusMark } from "../../atoms/status-mark";
import { columnSortToggle } from "../../atoms/column-sort";
import { favoriteMark, hideBox, importantMark, nameCell } from "../../molecules/name-cell";
import { fromToggle, nodeToggle } from "../../atoms/node-toggle";
import { hiddenCategories, isReviewRoot, isWorknode, linkCategory } from "../../../services/store/node-info";
import { sortedForColumns, isTailNode } from "../../../services/store/sort";
import { buildColumns, type Column } from "../../../hooks/column-model";
import { expand } from "../../../hooks/ops";
import { isManagedFolder, manageBox, manageHeader, managedNodes, manageSnapshot, sameManage, type ManageSnapshot } from "../../molecules/manage-row";
import { findNode, keyOf, leaveVirtual, listed, select, selectedNode, sortOf, startEdit, state, virtualRoot, type VirtualId } from "../../../services/store/state";
import { activeScope, filterSearching } from "../../../services/store/scope-filter";
import { isRenderingOther } from "../../../hooks/split";
import { reviewFilter, reviewGroup } from "../../../services/store/review-list";
import { virtualNodes } from "../../../services/store/virtual";
import { isListing, partialRows } from "../../../services/store/listing";
import { openVirtual } from "../../../hooks/virtual-nav";
import { emptyLine, entryBeside, headEntry, leadEntries, openEntry, placeEntries, virtualEntries, type VirtualEntry } from "../../molecules/virtual-entry";
import { markNodeItem, onItemClick, openOnDouble } from "../../molecules/node-item";
import type { TreeNode } from "../../../services/ipc/types";
import { openFolder } from "../../../hooks/path-actions";
import { focusItem } from "../../../hooks/focus-return";
import type { ViewMode } from "./view-mode";
import { createGridWindow, type GridWindow, type Layout } from "./grid-window";
import { isTemplatesHome, newTemplateItem } from "../../molecules/new-template-item";
import { emptyFolder, emptyState, settleRole } from "../../molecules/empty-state";
import { beginEntry, enterFromRight, entering } from "../../../services/motion";
import { tabEntering, takeFreshTab } from "../../../hooks/tabs";

// From this many rows a column builds only the ones in view; the root column, with its entries, is always small.
const WINDOW_ROWS = 200;

interface Line {
  key: string | null;
  build: () => HTMLElement;
}

// A big column waiting to be painted once mounted, with the lines of its path row and its roving row.
interface Painting {
  key: string;
  column: HTMLElement;
  layout: Layout;
  path: number;
  tab: number;
}

// The column listing the hits of a search typed after its folder's chip.
const isHitColumn = (col: Column): boolean => !col.listing && col.parent !== null && !isRenderingOther() && activeScope() === keyOf(col.parent.relParts);

const FILTERED ="Every review folder is hidden by a filter";

// Why an empty column is empty: a filter hides the review list, the list has nothing yet, or the folder has no content.
function emptyLegend(listing: VirtualEntry | null, parent: TreeNode | null): HTMLElement | null {
  if (listing) return emptyState("column-legend", listing.id === "review" && reviewFilter().hidden.length > 0 ? FILTERED : emptyLine(listing));
  if (parent === null) return null;
  if (isReviewRoot(parent)) return hiddenCategories(parent).length > 0 ? emptyState("column-legend", FILTERED) : null;
  return emptyFolder("column-legend", parent);
}

export function createColumnsView(): ViewMode {
  const root = el("div", { class: "columns", role: "group", "aria-label": "Storage columns" });
  const loading = new Set<string>();
  let openKey: string | null = null;
  // The deepest column stepped back from with Left; it stays open until the selection leaves its path.
  let held: string | null = null;
  let built: ManageSnapshot | null = null;
  let revealed: string | null = null;
  let sliding = new Set<string>();
  let shownColumns = new Set<string>();
  let windows = new Map<string, { column: HTMLElement; win: GridWindow }>();
  let painting: Painting[] = [];
  // The folder whose hits were shown by the last render, and its scroll from before they took the place of its contents.
  let shownHits: string | null = null;
  let scrollBeforeHits = 0;
  // A pane that opens or changes width shows the deepest column, which is the one in use.
  const resized = new ResizeObserver(() => { root.scrollLeft = root.scrollWidth; });

  function isOpen(n: TreeNode): boolean {
    const key = keyOf(n.relParts);
    const sel = state.selectedKey;
    return n.hasChildren && (sel === key ? openKey === key : (sel?.startsWith(`${key}/`) ?? false));
  }

  function openColumn(n: TreeNode): void {
    openKey = keyOf(n.relParts);
    select(n.relParts);
  }

  function pick(n: TreeNode): void {
    // A review entry always lists its contents beside the list, like a favorite.
    if (n.hasChildren && (state.settings.autoOpenColumns || state.virtual === "review")) openColumn(n);
    else select(n.relParts);
  }

  function buildItem(n: TreeNode, onPath: boolean, tabbable: boolean, siblings: string[]): HTMLElement {
    const open = isOpen(n);
    // Files show their picture as in List, with the type icon until it arrives or when there is none.
    const icon = n.file ? (fileThumb(n, () => folderIcon(n), { draggable: "false" }) as HTMLElement) : folderIcon(n, open);
    const lead = n.hasChildren ? nodeToggle(`${open ? "Close" : "Open"} ${n.name}`, open, icon) : icon;
    // A worknode shows its status before its name; other rows keep the status after the star.
    const item = el("div", { class: "col-item", role: "option", tabindex: tabbable ? "0" : "-1" }, ...hideBox(n), lead, ...(isWorknode(n) && n.status ? [statusMark(n.status)] : []), nameCell(n, false, true));
    markNodeItem(item, n);
    item.prepend(...manageBox(n, item));
    if (onPath && !item.classList.contains("selected")) item.classList.add("on-path");
    // Without a status the star takes the icon's place at the end of the row.
    if (n.favorite) item.append(favoriteMark());
    if (n.important) item.append(importantMark());
    if (n.status && !isWorknode(n)) item.append(statusMark(n.status));
    if (n.hasChildren) {
      lead.addEventListener("dblclick", () => openColumn(n));
      const chevron = nodeToggle(`Show contents of ${n.name}`, null, guiIcon("chevronRight"));
      chevron.classList.add("chevron");
      chevron.addEventListener("click", (ev) => {
        ev.stopPropagation();
        openColumn(n);
      });
      item.append(chevron);
    }
    onItemClick(item, n, () => siblings, () => pick(n));
    item.addEventListener("dblclick", (ev) => { if (!fromToggle(ev)) openOnDouble(n); });
    item.addEventListener("contextmenu", (ev) => nodeContextMenu(ev, n, root));
    return item;
  }

  // Only a virtual list is told apart by the open entry; folder columns keep their key, so moving between entries does not slide them again.
  const keyOfColumn = (c: HTMLElement) => (c.dataset.key === undefined ? `list|${state.virtual}` : c.dataset.key);

  // The tail group starts just past its separator.
  const sepCut = (rows: HTMLElement[]): number => {
    const sep = rows.findIndex((r, i) => r.classList.contains("col-sep") && i > 0);
    return sep < 0 ? rows.length : sep + 1;
  };

  function buildColumn(col: Column, index: number): HTMLElement {
    if (col.loading) return el("div", { class: "column loading", "aria-busy": "true" }, "Loading…");
    const listing = col.listing ? openEntry() : null;
    const column = el("div", { class: "column", role: "listbox", "aria-label": listing ? listing.label : `Contents of ${col.parent?.name ?? "storage"}` });
    const parentNode = col.parent;
    // The review list holds long link names, so it gets twice the width of an ordinary column.
    column.classList.toggle("review-list", listing?.id === "review" || (parentNode !== null && isReviewRoot(parentNode)));
    // The empty area of a column is a drop target for the folder it lists; "" is the storage root. A virtual list is no folder.
    if (!listing) column.dataset.key = parentNode ? keyOf(parentNode.relParts) : "";
    const native = listing ? virtualRoot(listing.id) : null;
    if (native) column.dataset.native = native;
    // Every level the database indexes has its edge marked, so where its scope ends shows.
    column.classList.toggle("db-edge", !listing && (parentNode?.relParts.length ?? 0) < state.depthLimit);
    column.addEventListener("contextmenu", (ev) => folderContextMenu(ev, parentNode, root));
    const hits = isHitColumn(col);
    const managed = !listing && !hits && isManagedFolder(column.dataset.key ?? "");
    const nodes = managed ? (managedNodes() ?? col.nodes) : col.nodes;
    const onPath = col.pathKey !== state.selectedKey ? nodes.find((n) => keyOf(n.relParts) === col.pathKey) : undefined;
    // The empty area of a column steps back to its row on the selected path, keeping that row's column open.
    column.addEventListener("click", (ev) => {
      if (!onPath || (ev.target instanceof Element && ev.target.closest(".col-item"))) return;
      openColumn(onPath);
      // The column background cannot take focus, so keys go back to the row that now holds it.
      root.querySelector<HTMLElement>('.col-item[tabindex="0"]')?.focus({ preventScroll: true });
    });
    // With nothing selected the entry row heading the root column holds the roving focus.
    const tabbableKey = state.selectedKey;
    // Not an item, so it cannot be selected; it only tells why the review list is empty.
    // A folder still being read closes with a quiet line instead of its empty legend; a quick one shows nothing until done.
    const readingKey = listing ? virtualRoot(state.virtual) : parentNode ? keyOf(parentNode.relParts) : null;
    const reading = readingKey !== null && isListing(readingKey);
    const painted = readingKey !== null && partialRows(readingKey) !== undefined;
    if (reading) column.setAttribute("aria-busy", "true");
    const legend = hits ? (nodes.length === 0 ? emptyState("column-legend", filterSearching() ? "Searching…" : "No matches") : null) : reading ? (painted ? emptyState("column-legend", "Loading…") : null) : nodes.length === 0 ? emptyLegend(listing, parentNode) : null;
    const siblings = nodes.map((n) => keyOf(n.relParts));
    const creator = !listing && !hits && isTemplatesHome(parentNode) ? newTemplateItem(parentNode, "col-item", "option") : null;
    const windowed = index > 0 && !creator && nodes.length >= WINDOW_ROWS;
    const lines = nodes.flatMap((n, i): Line[] => {
      const prev = nodes[i - 1];
      // Review links are grouped by category, so a change of category gets a line between the groups.
      const groupStart = prev && (listing?.id === "review" ? reviewGroup(prev) !== reviewGroup(n) : prev.linked && n.linked && linkCategory(prev) !== linkCategory(n));
      const tailStart = prev && !n.file && !isTailNode(prev) && isTailNode(n);
      const key = keyOf(n.relParts);
      const build = (): HTMLElement => {
        const item = buildItem(n, n === onPath, key === tabbableKey, siblings);
        // Only some rows of a big column are built, so each tells where it stands in the whole.
        if (windowed) {
          item.setAttribute("aria-setsize", String(nodes.length));
          item.setAttribute("aria-posinset", String(i + 1));
        }
        return item;
      };
      const item = { key, build };
      return groupStart || tailStart ? [{ key: null, build: () => el("div", { class: "col-sep", role: "separator" }) }, item] : [item];
    });
    const head = [...(listing ? [] : [columnSortToggle(column.dataset.key ?? "")]), ...(managed ? [manageHeader("col-item")] : []), ...(creator ? [creator] : [])];
    const tail = legend && !creator ? [legend] : [];
    if (windowed) {
      // Focusable from code, so the keys still work while the roving row is scrolled out and unbuilt.
      column.tabIndex = -1;
      const at = (key: string | null): number => (key === null ? -1 : lines.findIndex((l) => l.key === key));
      painting.push({ key: keyOfColumn(column), column, layout: { total: lines.length, build: (i) => (lines[i] as Line).build(), head, tail }, path: at(col.pathKey), tab: at(tabbableKey) });
      return column;
    }
    const rows = lines.map((l) => l.build());
    column.append(...head, ...(index === 0 ? placeEntries(virtualEntries("col-item", "option", { tabbable: state.selectedKey === null, marker: "chevron" }), rows, sepCut(rows)) : rows), ...tail);
    settleRole(column);
    return column;
  }


  async function enterChildren(n: TreeNode): Promise<void> {
    if (n.file) return;
    if (!n.hasChildren) {
      openColumn(n);
      if (isTemplatesHome(n)) requestAnimationFrame(() => root.querySelector<HTMLElement>(".new-template")?.focus());
      return;
    }
    if (n.children === null) await expand(n);
    const first = sortedForColumns(listed(n.children ?? []), sortOf(keyOf(n.relParts)), state.settings.pinFavorites)[0];
    if (first) select(first.relParts);
    else openColumn(n);
  }

  // The entries sit between the root folders, so the root column steps in the order it is drawn.
  function stepRoot(n: TreeNode | null, nodes: TreeNode[], step: 1 | -1): boolean {
    const items = [...(root.querySelector(".column")?.querySelectorAll<HTMLElement>(":scope > .col-item") ?? [])];
    const at = n === null ? items.findIndex((e) => e.dataset.entry === state.virtual) : state.virtual === null ? items.findIndex((e) => e.dataset.key === keyOf(n.relParts)) : -1;
    if (at < 0 || state.virtual === "board") return false;
    const next = items[(at + step + items.length) % items.length];
    const entry = next?.dataset.entry;
    if (entry) {
      void openVirtual(entry as VirtualId);
      return true;
    }
    const target = nodes.find((x) => keyOf(x.relParts) === next?.dataset.key);
    if (!target) return false;
    if (state.virtual !== null) leaveVirtual();
    pick(target);
    return true;
  }

  function onKey(ev: KeyboardEvent): void {
    // Modified arrows belong to the global shortcuts (Ctrl+Right, Alt+Down, Alt+Up).
    if (ev.ctrlKey || ev.altKey || ev.metaKey) return;
    // A focused hide box keeps its own Space.
    if (ev.target instanceof HTMLInputElement) return;
    // The empty-state button keeps its own Enter and Space.
    if (ev.target instanceof Element && ev.target.closest(".empty-state")) return;
    const n = selectedNode();
    if (menuKey(ev, root, n, ".col-item.selected")) return;
    const cols = buildColumns(openKey, held);
    if ((ev.key === "ArrowDown" || ev.key === "ArrowUp") && stepRoot(n, cols[0]?.nodes ?? [], ev.key === "ArrowDown" ? 1 : -1)) {
      ev.preventDefault();
      return;
    }
    const head = headEntry();
    // The entries head the root column, so with nothing selected the arrows start from the current one.
    if (n === null && head && state.virtual !== "board") {
      const first = cols[0]?.nodes[0];
      const before = entryBeside(head, -1);
      const after = entryBeside(head, 1);
      switch (ev.key) {
        case "ArrowDown":
          if (after) void openVirtual(after.id);
          else if (first) {
            leaveVirtual();
            pick(first);
          }
          break;
        case "ArrowUp":
          if (!before) return;
          void openVirtual(before.id);
          break;
        case "ArrowRight": {
          const entered = state.virtual === head.id ? virtualNodes()[0] : undefined;
          if (entered) select(entered.relParts);
          else void openVirtual(head.id);
          break;
        }
        default:
          return;
      }
      ev.preventDefault();
      return;
    }
    // A folder listed by a virtual entry also sits in its real column, so the later column is the one the selection is in.
    const siblings = (n ? [...cols].reverse().find((c) => c.nodes.includes(n)) : cols[cols.length - 1])?.nodes ?? [];
    const i = n ? siblings.indexOf(n) : -1;
    const at = (j: number): TreeNode | undefined => siblings[Math.max(0, Math.min(siblings.length - 1, j))];
    const go = (j: number) => {
      const target = at(j);
      if (target) select(target.relParts);
    };
    const move = (j: number) => {
      const target = at(j);
      if (target) pick(target);
    };
    switch (ev.key) {
      // The ends wrap around, so the last row leads back to the first and the first to the last.
      case "ArrowDown": move(i + 1 >= siblings.length ? 0 : i + 1); break;
      case "ArrowUp":
        if (head && i === 0 && siblings === cols[0]?.nodes) void openVirtual(leadEntries().at(-1)?.id ?? head.id);
        else move(i < 0 ? 0 : i === 0 ? siblings.length - 1 : i - 1);
        break;
      case "Home": move(0); break;
      case "End": move(siblings.length - 1); break;
      case "ArrowRight": if (n) void enterChildren(n); break;
      case "ArrowLeft": {
        // A listed entry steps back to its virtual list, not to the real folder it lives in.
        if (state.virtual !== null && (n === null || keyOf(n.relParts) === state.via)) {
          void openVirtual(state.virtual);
          break;
        }
        const parent = n && n.relParts.length > 1 ? findNode(n.relParts.slice(0, -1)) : null;
        if (!n || !parent) break;
        const from = keyOf(n.relParts);
        const keep = openKey === from ? from : keyOf(parent.relParts);
        if (held === null || !held.startsWith(`${keep}/`)) held = keep;
        select(parent.relParts);
        break;
      }
      case "F2": if (n) startEdit(n.relParts); break;
      case "Enter":
        if (n?.file) void openFolder(n);
        else if (n) void enterChildren(n);
        else go(Math.max(i, 0));
        break;
      case " ":
        if (n?.hasChildren) openColumn(n);
        else go(Math.max(i, 0));
        break;
      default:
        return;
    }
    ev.preventDefault();
  }

  // The snapshot only carries the first level, so deeper children are fetched when a column opens.
  function loadSelectedChildren(): void {
    const n = selectedNode();
    if (!n || !n.hasChildren || n.children !== null) return;
    const key = keyOf(n.relParts);
    if (loading.has(key) || key !== openKey) return;
    loading.add(key);
    void expand(n).finally(() => loading.delete(key));
  }

  return {
    id: "columns",
    label: "Columns",
    // A selected folder whose column is not open is only selected, so the folder shown is the deepest column's.
    openFolder() {
      // While stepping back, the folder shown is the column holding the selection.
      if (held !== null) return state.selectedKey === null ? null : findNode(state.selectedKey.split("/").slice(0, -1));
      return buildColumns(openKey === state.selectedKey ? openKey : null).at(-1)?.parent ?? null;
    },
    mount(host) {
      // Coming back to this view slides its content in again.
      shownColumns.clear();
      root.addEventListener("keydown", onKey);
      // A row sliding in reaches past the column, and scrolling the selection into view would shift the column sideways.
      root.addEventListener("scroll", (ev) => { if (ev.target instanceof HTMLElement && ev.target.classList.contains("column") && ev.target.scrollLeft !== 0) ev.target.scrollLeft = 0; }, true);
      // Space beside the columns belongs to the deepest one.
      root.addEventListener("contextmenu", (ev) => folderContextMenu(ev, buildColumns(openKey, held).at(-1)?.parent ?? null, root));
      host.append(root);
      resized.observe(root);
    },
    render() {
      // An opened column lasts only while its folder stays selected; selecting another row closes it.
      // A folder opened from elsewhere, such as the navigation pane, shows its column.
      if (state.entering !== null && state.entering === state.selectedKey) {
        openKey = state.entering;
        state.entering = null;
      }
      if (openKey !== state.selectedKey) openKey = null;
      const sel = state.selectedKey;
      if (held !== null && (sel === null || (held !== sel && !held.startsWith(`${sel}/`)))) held = null;
      if (sameManage(built)) return;
      const hadFocus = root.contains(document.activeElement);
      // Rebuilding the columns resets every scroll offset, so each one is kept by its folder key.
      const offsets = new Map(Array.from(root.querySelectorAll<HTMLElement>(".column[data-key]"), (c): [string, number] => [c.dataset.key ?? "", c.scrollTop]));
      const left = root.scrollLeft;
      const cols = buildColumns(openKey, held);
      // A last column holding folders keeps room for the next one, so opening it does not jump the view sideways.
      const last = cols.at(-1);
      // While a column loads or streams, its folder's own flag says whether folders are coming.
      const reserve = last && (last.nodes.some((n) => !n.file) || last.parent?.hasFolders === true) ? [el("div", { class: "column column-reserve", "aria-hidden": "true" })] : [];
      const tops = new Map(Array.from(windows, ([k, w]): [string, number] => [k, w.column.scrollTop]));
      // The hits start at the top, and the folder's own scroll comes back with its contents.
      const hitColumn = cols.find(isHitColumn);
      const hitKey = hitColumn?.parent ? keyOf(hitColumn.parent.relParts) : null;
      const scopeKey = hitKey ?? shownHits;
      if (scopeKey !== null && (hitKey !== null) !== (shownHits !== null)) {
        if (hitKey !== null) scrollBeforeHits = tops.get(scopeKey) ?? offsets.get(scopeKey) ?? 0;
        const top = hitKey !== null ? 0 : scrollBeforeHits;
        offsets.set(scopeKey, top);
        tops.set(scopeKey, top);
      }
      shownHits = hitKey;
      painting = [];
      root.replaceChildren(...cols.map(buildColumn), ...reserve);
      windows.forEach((w) => w.win.stop());
      // A big column is measured once mounted; the window it replaces hands on its measures, so no first guess is built.
      windows = new Map(
        painting.map((p): [string, { column: HTMLElement; win: GridWindow }] => {
          const win = createGridWindow(p.column, windows.get(p.key)?.win.metrics() ?? null);
          win.paint(p.layout, tops.get(p.key) ?? offsets.get(p.key) ?? 0);
          return [p.key, { column: p.column, win }];
        }),
      );
      root.scrollLeft = left;
      root.querySelectorAll<HTMLElement>(".column[data-key]").forEach((c) => { if (!windows.has(c.dataset.key ?? "")) c.scrollTop = offsets.get(c.dataset.key ?? "") ?? 0; });
      // Only a move of the path or a new column scrolls; any other render must not fight the user's scrolling.
      const reveal = `${state.selectedKey}|${openKey}|${root.childElementCount}`;
      // The path row of a big column is built before the slide starts and the scroll below looks for it.
      if (reveal !== revealed) painting.forEach((p) => windows.get(p.key)?.win.reveal(p.path, "nearest"));
      built = manageSnapshot();
      // Each newly opened column slides its folders and files in; a repaint during the slide resumes it.
      const columns = [...root.querySelectorAll<HTMLElement>(":scope > .column")];
      const fresh = state.tree !== null && takeFreshTab();
      const opened = columns.filter((c) => (fresh || !shownColumns.has(keyOfColumn(c))) && c.querySelector(".col-item"));
      if (state.tree !== null && opened.length > 0 && tabEntering()) {
        beginEntry();
        sliding = new Set(opened.map(keyOfColumn));
      }
      if (!entering()) sliding.clear();
      // Each deeper column starts 100 ms after the one before it.
      columns.filter((c) => sliding.has(keyOfColumn(c))).forEach((c, depth) => enterFromRight([...c.querySelectorAll<HTMLElement>(":scope > .col-item")], depth * 100));
      shownColumns = new Set(columns.filter((c) => c.querySelector(".col-item")).map(keyOfColumn));
      if (reveal !== revealed) {
        revealed = reveal;
        root.querySelectorAll<HTMLElement>(".col-item.on-path, .col-item.selected").forEach((e) => {
          // A multi-selection marks many rows; only the path's own row is followed.
          if (!e.classList.contains("selected") || e.dataset.key === state.selectedKey) e.scrollIntoView({ block: "nearest", inline: "nearest" });
        });
        root.lastElementChild?.scrollIntoView({ block: "nearest", inline: "nearest" });
      }
      if (hadFocus) (root.querySelector<HTMLElement>('.col-item[tabindex="0"]') ?? painting.find((p) => p.tab >= 0)?.column)?.focus({ preventScroll: true });
      loadSelectedChildren();
    },
    focus() {
      const holder = painting.find((p) => p.tab >= 0);
      if (holder && !root.querySelector('.col-item[tabindex="0"]')) windows.get(holder.key)?.win.reveal(holder.tab, "nearest");
      focusItem(root.querySelector<HTMLElement>('.col-item[tabindex="0"]'));
    },
    destroy() {
      revealed = null;
      windows.forEach((w) => w.win.stop());
      windows.clear();
      resized.disconnect();
      root.remove();
    },
  };
}