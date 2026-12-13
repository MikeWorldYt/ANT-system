// Grid, List, Details and Cards views: the contents of one folder as large icons, plain rows, rows with columns or icons with details, entered with double click or Enter.
import { folderContextMenu, menuKey, nodeContextMenu } from "../../organisms/menus/context-menu";
import { el } from "../../dom";
import { guiIcon } from "../../atoms/gui-icons";
import { folderIcon } from "../../atoms/icons";
import { fileThumb } from "../../atoms/thumb";
import { statusMark } from "../../atoms/status-mark";
import { favoriteMark, hideBox, importantMark, nameCell } from "../../molecules/name-cell";
import { nodeToggle } from "../../atoms/node-toggle";
import { sortedForColumns } from "../../../services/store/sort";
import { expand } from "../../../hooks/ops";
import { isManagedFolder, manageBox, manageHeader, managedNodes, manageSnapshot, sameManage, type ManageSnapshot } from "../../molecules/manage-row";
import { findNode, keyOf, listed, select, selectedNode, notify, SEARCH_SORT_KEY, sortOf, startEdit, state, virtualRoot, type VirtualId } from "../../../services/store/state";
import { virtualNodes } from "../../../services/store/virtual";
import { activeScope, clearFilter, filterNodes, filterQuery, filterSearching } from "../../../services/store/scope-filter";
import { isRenderingOther } from "../../../hooks/split";
import { isListing, partialRows } from "../../../services/store/listing";
import { isMainCategory } from "../../../services/store/node-info";
import { openVirtual } from "../../../hooks/virtual-nav";
import { isTail } from "../../../services/store/sort";
import { emptyLine, entryType, openEntry, placeEntries, rootEntries, virtualEntries, type VirtualEntry } from "../../molecules/virtual-entry";
import { keepRows, markNodeItem, onItemClick, openOnDouble } from "../../molecules/node-item";
import type { TreeNode } from "../../../services/ipc/types";
import { openFolder } from "../../../hooks/path-actions";
import { openTab, tabEntering, takeFreshTab } from "../../../hooks/tabs";
import { isTemplatesHome, newTemplateItem } from "../../molecules/new-template-item";
import { emptyFolder, emptyState, settleRole } from "../../molecules/empty-state";
import type { ViewMode } from "./view-mode";
import { requestFolderSizes } from "../../../hooks/folder-sizes";
import { focusItem, isLanding, refocusSelection } from "../../../hooks/focus-return";
import { detailCells, detailsHeader, entryCells, detailTemplate, fileKind } from "./details-cells";
import { shownColumns } from "../../../services/store/details-columns";
import { createGridWindow, WINDOW_FROM } from "./grid-window";
import { beginEntry, enterFromRight, entering } from "../../../services/motion";

// One line under each root tile in the grid says what it is for, so a new Storage explains itself.
const ENTRY_HINTS: Record<string, string> = { favorites: "Pinned folders", downloads: "Your downloads", review: "Files to sort", documents: "System documents", pictures: "System pictures", music: "System music", videos: "System videos", desktop: "System desktop" };
const ROOT_HINTS: Record<string, string> = { REC: "Screen recordings", SS: "Captures", TPL: "Worknode templates" };
const rootHint = (n: TreeNode): string | null => (n.file ? null : (ROOT_HINTS[n.nodeType?.base ?? ""] ?? (isMainCategory(n) ? "Your area" : null)));
// In Details an entry lines up as a row: its icon and label take the Name column and its kind the Type column.
function asDetailRow(entry: HTMLElement, type = entryType(entry.dataset.entry as VirtualId)): HTMLElement {
  entry.replaceChildren(el("span", { class: "detail-lead", role: "gridcell" }, ...entry.childNodes), ...entryCells(type));
  return entry;
}

// A line that is no item, such as the empty message, takes a row of its own so the grid holds only rows.
const soloRow = (line: HTMLElement): HTMLElement => el("div", { role: "row" }, el("div", { role: "gridcell" }, line));

// The child of `to` on the way down to `from`, when `from` lies inside it.
function childToward(from: string | null, to: string | null): string | null {
  if (from === null || (to !== null && !from.startsWith(`${to}/`))) return null;
  return from.split("/").slice(0, to === null ? 1 : to.split("/").length + 1).join("/");
}

const hintLine = (text: string) => el("span", { class: "tile-hint" }, text);

function createFolderView(id: string, label: string, rootClass: string, detail?: (n: TreeNode) => string, columns = false): ViewMode {
  // Details has columns under a header, so it is a grid of rows; the other views are plain lists of options.
  const rowRole = columns ? "row" : "option";
  const root = el("div", { class: rootClass, role: columns ? "grid" : "listbox", "aria-label": "Folder contents" });
  const loading = new Set<string>();
  // Key of the folder being shown; null is the Storage root.
  let folder: string | null = null;
  let shownFolder: string | null = null;
  // The folder's scroll from before search hits took the place of its contents, which comes back with them.
  let scrollBeforeHits = 0;
  let showedHits = false;
  let revealed: string | null = null;
  let sliding: string | null = null;
  let shownKey: string | null = null;
  // A folder reached from the keyboard or the address bar, whose item takes the selection once its rows are read.
  let pick: { folder: string | null; child: string | null } | null = null;
  // Entering a folder not read yet empties the list, so the focus falls to the page until the rows arrive.
  let owedFocus = false;
  const gridWindow = createGridWindow(root);
  // Every tile in the order drawn, built or not, so the arrows walk past the rows a big folder keeps unbuilt.
  let order: { key?: string; entry?: VirtualId }[] = [];
  let tabbableAt = -1;
  const selectedAt = (): number => (state.selectedKey === null ? -1 : order.findIndex((o) => o.key === state.selectedKey));
  const jump = el("button", { type: "button", class: "jump-selection", "aria-label": "Back to the selected item", title: "Back to the selected item", hidden: "" });
  jump.addEventListener("click", () => {
    if (!root.querySelector(".grid-item.selected")) gridWindow.reveal(selectedAt(), "center");
    const sel = root.querySelector<HTMLElement>(".grid-item.selected");
    sel?.scrollIntoView({ block: "center" });
    sel?.focus({ preventScroll: true });
  });
  // The arrow appears only while the selection is scrolled out of sight, and points the way back to it.
  function updateJump(): void {
    const sel = root.querySelector<HTMLElement>(".grid-item.selected");
    const box = root.getBoundingClientRect();
    const r = sel?.getBoundingClientRect();
    // A selection in rows not built is above or below by its place in the list.
    const at = sel || !gridWindow.isOn() ? -1 : selectedAt();
    const { start, end } = gridWindow.range();
    const above = r !== undefined ? r.bottom < box.top : at >= 0 && at < start;
    const below = r !== undefined ? r.top > box.bottom : at >= end;
    jump.hidden = !(above || below);
    jump.classList.toggle("down", below);
    // Fixed to the window, so it is placed at the list's bottom-right corner whatever box holds the list.
    jump.style.left = `${box.right - 54}px`;
    jump.style.top = `${box.bottom - 54}px`;
  }

  // Selecting inside the folder keeps it; any other selection (breadcrumb, back, search) moves the grid there.
  // The hits of a search typed after the folder's chip take the place of its contents.
  const hitsShown = (): boolean => !isRenderingOther() && activeScope() !== null && activeScope() === folder;

  function syncFolder(): void {
    const scope = isRenderingOther() ? null : activeScope();
    if (scope !== null) {
      folder = scope;
      return;
    }
    const key = state.selectedKey;
    // An open virtual list is shown until one of its entries is entered; below it the grid moves as in any folder.
    if (key === null || (state.virtual !== null && folder === null && state.virtualKeys.includes(key))) {
      folder = null;
      return;
    }
    const parts = key.split("/");
    const parent = parts.length > 1 ? parts.slice(0, -1).join("/") : null;
    if (key === state.entering) {
      state.entering = null;
      if (selectedNode()?.file === false) {
        folder = key;
        return;
      }
    }
    // A restored tab or launch shows the folder it showed, not the folder selected in it.
    if (state.showing !== undefined && (state.showing === parent || state.showing === key)) {
      folder = state.showing;
      state.showing = undefined;
      return;
    }
    if (key === folder || parent === folder) return;
    const next = selectedNode()?.hasChildren ? key : parent;
    // A native folder itself is no node, so a selection left on a deleted entry falls back to its list.
    folder = next !== null && next === virtualRoot(state.virtual) ? null : next;
  }

  let built: ManageSnapshot | null = null;

  function folderNode(): TreeNode | null {
    return folder === null ? null : findNode(folder.split("/"));
  }

  function shownNodes(): TreeNode[] {
    if (hitsShown()) return sortedForColumns(listed(filterNodes()), sortOf(folder ?? ""), state.settings.pinFavorites);
    if (state.virtual !== null && folder === null) return virtualNodes();
    const open = folderNode();
    const base = folder === null ? (state.tree?.nodes ?? []) : (open?.children ?? partialRows(folder) ?? []);
    return (isManagedFolder(folder ?? "") ? managedNodes() : null) ?? sortedForColumns(listed(base), sortOf(folder ?? ""), state.settings.pinFavorites);
  }

  // The snapshot only carries the first level, so the folder's children are fetched when it is shown.
  function loadChildren(): void {
    const open = folderNode();
    if (!open || !open.hasChildren || open.children !== null || folder === null || loading.has(folder)) return;
    const key = folder;
    loading.add(key);
    void expand(open).finally(() => loading.delete(key));
  }

  function enter(n: TreeNode): void {
    if (n.file) return;
    if (hitsShown()) clearFilter();
    // Opening a hit in place would leave the search, so it opens in its own tab.
    if (state.virtual === "search" && folder === null) {
      void openTab(n.relParts);
      return;
    }
    folder = keyOf(n.relParts);
    select(n.relParts);
  }

  // A file's thumbnail replaces its icon once the shell has drawn it.
  function previewIcon(n: TreeNode): HTMLElement {
    return fileThumb(n, () => folderIcon(n), { draggable: "false" }) as HTMLElement;
  }

  function buildItem(n: TreeNode, tabbable: boolean): HTMLElement {
    const icon = n.file ? previewIcon(n) : folderIcon(n);
    const art = n.hasChildren ? nodeToggle(`Open ${n.name}`, null, folderIcon(n)) : el("span", {}, icon);
    art.classList.add("grid-art");
    // Details has a Status column and room for the flags after the name, so nothing is laid over its small icon.
    if (!columns) {
      if (n.favorite) art.append(favoriteMark());
      if (n.important) art.append(importantMark());
      if (n.status) art.append(statusMark(n.status));
    }
    const lead = [...hideBox(n), art, detail ? el("div", { class: "card-text" }, nameCell(n, false), el("span", { class: "card-detail" }, detail(n))) : nameCell(n, columns, false, !columns)];
    // In Details the icon, its marks and the name share the Name column, so every row lines up under the header.
    const leadBox = columns ? el("span", { class: "detail-lead", role: "gridcell" }, ...lead) : null;
    const item = el("div", { class: "grid-item", role: rowRole, tabindex: tabbable ? "0" : "-1" }, ...(leadBox ? [leadBox] : lead));
    if (columns) item.append(...detailCells(n, true));
    markNodeItem(item, n);
    // Card names truncate, so the tooltip leads with the full one.
    if (detail) item.title = `${n.name}
${item.title}`;
    (leadBox ?? item).prepend(...manageBox(n, item));
    onItemClick(item, n, () => shownNodes().map((s) => keyOf(s.relParts)), () => select(n.relParts));
    // As in Explorer, a double click opens; the name renames on a slow second click.
    item.addEventListener("dblclick", () => (n.file ? openOnDouble(n) : enter(n)));
    item.addEventListener("contextmenu", (ev) => nodeContextMenu(ev, n, root));
    return item;
  }

  // In the root grid every entry leads; an open list and a folder have none.
  const leadEntries = (): VirtualEntry[] => {
    const open = openEntry();
    return folder !== null || open ? [] : rootEntries();
  };

  function perRow(): number {
    if (gridWindow.isOn()) return gridWindow.perRow();
    const items = [...root.querySelectorAll<HTMLElement>(".grid-item")];
    const top = items[0]?.offsetTop;
    return Math.max(1, items.filter((i) => i.offsetTop === top).length);
  }

  function showMark(): void {
    const tile = state.marked ? root.querySelector<HTMLElement>(`.grid-item[data-entry="${state.marked}"]`) : null;
    if (!tile) return;
    root.querySelectorAll(".grid-item.selected").forEach((t) => t.classList.remove("selected"));
    root.querySelectorAll<HTMLElement>('.grid-item[tabindex="0"]').forEach((t) => (t.tabIndex = -1));
    tile.classList.add("selected");
    tile.tabIndex = 0;
    tile.focus({ preventScroll: true });
    tile.scrollIntoView({ block: "nearest" });
  }
  function markEntry(id: VirtualId): void {
    state.marked = id;
    if (state.selectedKey !== null) return select(null);
    showMark();
    notify();
  }

  function onKey(ev: KeyboardEvent): void {
    // Modified arrows belong to the global shortcuts (Ctrl+Right, Alt+Down, Alt+Up).
    if (ev.ctrlKey || ev.altKey || ev.metaKey) return;
    // The empty-state button keeps its own Enter and Space.
    if (ev.target instanceof Element && ev.target.closest(".empty-state")) return;
    const n = selectedNode();
    if (menuKey(ev, root, n, ".grid-item.selected")) return;
    // Entries sit between the folders, so the arrows walk the tiles in the order they are drawn.
    const nodes = shownNodes();
    const i = order.findIndex((o) => (o.entry ? o.entry === state.marked : o.key !== undefined && state.selectedKeys.includes(o.key)));
    const go = (j: number) => {
      const at = Math.max(0, Math.min(order.length - 1, j));
      if (at === i) return;
      const tile = order[at];
      if (tile?.entry) return markEntry(tile.entry);
      const target = nodes.find((x) => keyOf(x.relParts) === tile?.key);
      if (target) select(target.relParts);
    };
    switch (ev.key) {
      case "ArrowRight": go(i + 1); break;
      case "ArrowLeft": go(i < 0 ? 0 : i - 1); break;
      case "ArrowDown": go(i < 0 ? 0 : i + perRow()); break;
      case "ArrowUp": go(i < 0 ? 0 : i - perRow()); break;
      case "Home": go(0); break;
      case "End": go(order.length - 1); break;
      case "F2": if (n) startEdit(n.relParts); break;
      case "Enter":
        if (state.marked && state.selectedKey === null) void openVirtual(state.marked);
        else if (i < 0) go(0);
        else if (n?.file) void openFolder(n);
        else if (n) enter(n);
        break;
      default:
        return;
    }
    ev.preventDefault();
  }

  return {
    id,
    label,
    openFolder() {
      syncFolder();
      return folderNode();
    },
    mount(host) {
      // Coming back to this view slides its content in again.
      shownFolder = null;
      root.addEventListener("keydown", onKey);
      root.addEventListener("contextmenu", (ev) => folderContextMenu(ev, folderNode(), root));
      root.addEventListener("scroll", updateJump, { passive: true });
      jump.replaceChildren(guiIcon("up"));
      host.append(root, jump);
    },
    render() {
      syncFolder();
      const listing = folder === null ? openEntry() : null;
      // The background is a drop target for the folder shown; a virtual list is no folder.
      if (listing) delete root.dataset.key;
      else root.dataset.key = folder ?? "";
      const native = listing ? virtualRoot(listing.id) : null;
      if (native) root.dataset.native = native;
      else delete root.dataset.native;
      if (state.selectedKey !== null || state.virtual !== null) state.marked = null;
      if (sameManage(built)) return;
      const hadFocus = root.contains(document.activeElement);
      const nodes = shownNodes();
      const place = `${state.virtual}|${folder}`;
      const moved = shownFolder !== place;
      // Leaving a folder for one above it lands on the folder left, else on the first item; a selection already inside, as a restored one, is kept.
      if (moved && (hadFocus || isLanding()) && state.selectedKey === folder) pick = { folder, child: childToward(shownKey, folder) };
      if (pick !== null && (pick.folder !== folder || state.selectedKey !== folder)) pick = null;
      else if (pick !== null) {
        const child = pick.child;
        const target = nodes.find((n) => keyOf(n.relParts) === child) ?? (folder !== null ? nodes[0] : undefined);
        if (target || folder === null) pick = null;
        if (target) select(target.relParts);
      }
      shownKey = folder;
      // With nothing selected the entry tile leads the roving focus.
      const entryTabbable = leadEntries().length > 0 && state.selectedKey === null;
      const tabbable = entryTabbable ? undefined : (nodes.find((n) => keyOf(n.relParts) === state.selectedKey) ?? nodes[0]);
      const open = folderNode();
      const hits = hitsShown();
      const empty = !hits && nodes.length === 0 && open !== null && open.children !== null;
      // A folder still being read shows the rows that arrived, closed by a quiet line instead of its empty state; a quick one shows nothing until done.
      const loadingKey = listing ? virtualRoot(state.virtual) : folder;
      const busy = loadingKey !== null && isListing(loadingKey);
      const painted = loadingKey !== null && partialRows(loadingKey) !== undefined;
      const legend = busy ? (painted ? emptyState("grid-legend", "Loading…") : null) : listing && nodes.length === 0 ? emptyState("grid-legend", emptyLine(listing)) : hits && nodes.length === 0 ? emptyState("grid-legend", filterSearching() ? "Searching…" : "No matches") : empty && open !== null ? emptyFolder("grid-legend", open) : null;
      root.setAttribute("aria-busy", String(busy));
      const columnKey = folder ?? virtualRoot(state.virtual) ?? (state.virtual === "search" ? SEARCH_SORT_KEY : "");
      if (columns) root.style.setProperty("--detail-cols", detailTemplate(columnKey));
      const manage = !hits && isManagedFolder(folder ?? "") ? [manageHeader("manage-bar")] : [];
      const header = [...(columns ? manage.map(soloRow) : manage), ...(columns ? [detailsHeader(columnKey)] : [])];
      const creator = !listing && !hits && isTemplatesHome(open) ? [newTemplateItem(open, "grid-item", rowRole)].map((c) => (columns ? asDetailRow(c, "") : c)) : [];
      const legendLine = legend && creator.length === 0 ? [columns ? soloRow(legend) : legend] : [];
      // Rebuilding empties the list for a moment, which would drop the scroll back to the top.
      if (hits && !showedHits) scrollBeforeHits = root.scrollTop;
      const keepScroll = moved ? 0 : hits === showedHits ? root.scrollTop : hits ? 0 : scrollBeforeHits;
      showedHits = hits;
      shownFolder = place;
      tabbableAt = tabbable ? nodes.indexOf(tabbable) : -1;
      // A big folder or native list builds only the rows in view; the Storage root, with its entries, is always small.
      if ((listing !== null || folder !== null) && creator.length === 0 && nodes.length >= WINDOW_FROM) {
        order = nodes.map((n) => ({ key: keyOf(n.relParts) }));
        const build = (i: number): HTMLElement => {
          const n = nodes[i] as TreeNode;
          const item = buildItem(n, n === tabbable);
          // The header is the grid's first row, so the rows count from the second.
          if (columns) item.setAttribute("aria-rowindex", String(i + 2));
          else {
            item.setAttribute("aria-setsize", String(nodes.length));
            item.setAttribute("aria-posinset", String(i + 1));
          }
          return item;
        };
        if (columns) root.setAttribute("aria-rowcount", String(nodes.length + 1));
        gridWindow.paint({ total: nodes.length, build, head: header, tail: legendLine }, keepScroll);
      } else if (!keepRows(root, !moved && sliding === null && !gridWindow.isOn(), [nodes, place, open, state.editing, state.hidingLinks, busy, painted, empty, columnKey, JSON.stringify(sortOf(columnKey)), root.style.getPropertyValue("--detail-cols"), filterQuery()], tabbable ? keyOf(tabbable.relParts) : null)) {
        gridWindow.off();
        root.removeAttribute("aria-rowcount");
        const entryOptions = { tabbable: entryTabbable, mark: markEntry };
        const items = nodes.map((n) => buildItem(n, n === tabbable));
        const tail = nodes.findIndex((n) => !n.file && isTail(n.name));
        const placed = listing ? items : folder === null ? placeEntries(virtualEntries("grid-item", rowRole, entryOptions).map((e) => (columns ? asDetailRow(e) : e)), items, tail < 0 ? items.length : tail) : items;
        if (id === "grid" && folder === null && !listing) {
          for (const tile of placed) {
            const node = tile.dataset.key ? findNode(tile.dataset.key.split("/")) : null;
            const hint = tile.dataset.entry ? ENTRY_HINTS[tile.dataset.entry] : node ? rootHint(node) : null;
            if (hint) tile.append(hintLine(hint));
          }
        }
        order = placed.map((t) => ({ key: t.dataset.key, entry: t.dataset.entry as VirtualId | undefined }));
        root.replaceChildren(...header, ...creator, ...placed, ...legendLine);
        root.scrollTop = keepScroll;
      }
      if (columns) root.setAttribute("aria-colcount", String(shownColumns().length));
      else settleRole(root);
      // Each newly opened place slides in, folders and files alike; a repaint during the slide resumes it.
      const fresh = state.tree !== null && takeFreshTab();
      if (state.tree !== null && (fresh || moved) && tabEntering()) {
        beginEntry();
        sliding = place;
      }
      if (sliding !== place || !entering()) sliding = null;
      if (sliding !== null) enterFromRight([...root.querySelectorAll<HTMLElement>(".grid-item")]);
      built = manageSnapshot();
      showMark();
      // Only a new selection is brought into view; any other render leaves the scroll where the user put it.
      const picked = `${place}|${state.selectedKey}`;
      if (picked !== revealed) {
        gridWindow.reveal(selectedAt(), "nearest");
        root.querySelector(".grid-item.selected")?.scrollIntoView({ block: "nearest" });
      }
      revealed = picked;
      updateJump();
      // The roving item may sit in rows not built; the list itself then takes the Tab stop, and its arrow keys still work.
      if (root.querySelector('.grid-item[tabindex="0"]') || !gridWindow.isOn()) root.removeAttribute("tabindex");
      else root.tabIndex = 0;
      if (hadFocus) (root.querySelector<HTMLElement>('.grid-item[tabindex="0"]') ?? root).focus({ preventScroll: true });
      const landing = isLanding();
      if (hadFocus || owedFocus || landing) owedFocus = !refocusSelection(landing) || (landing && !root.contains(document.activeElement));
      loadChildren();
      if (columns) requestFolderSizes(nodes);
    },
    focus() {
      if (!root.querySelector('.grid-item[tabindex="0"]')) gridWindow.reveal(tabbableAt, "nearest");
      focusItem(root.querySelector<HTMLElement>('.grid-item[tabindex="0"]') ?? (gridWindow.isOn() ? root : null));
    },
    destroy() {
      root.remove();
      jump.remove();
    },
  };
}

export const createGridView = () => createFolderView("grid", "Grid", "grid");
export const createCardsView = () => createFolderView("cards", "Cards", "grid cards", fileKind);
export const createListView = () => createFolderView("list", "List", "grid list");
export const createDetailsView = () => createFolderView("details", "Details", "grid list details", undefined, true);
