// Context menu shared by every view; item enablement comes only from node.actions.
import { guiIcon } from "../../atoms/gui-icons";
import { kindIcon } from "../../atoms/icons";
import { statusIcon } from "../../atoms/status-mark";
import { importantLabel, isWorknode, knownOwners, ownersOf, STATUSES, TYPES } from "../../../services/store/node-info";
import { hideMany, hideNode, remove, removeDownloads, removeMany, setDetails, setFavorite, setFavorites, setImportant, setLinkHidden, setManyDetails, setOwners, setType } from "../../../hooks/ops";
import { revealNode, suggestSearch } from "../../../services/ipc/api";
import { reportError } from "../bars/status-line";
import { createShortcut, putOnClipboard } from "../../../hooks/folder-share";
import { openTab } from "../../../hooks/tabs";
import { copyPath, openFolder, openInApp, openInSplit } from "../../../hooks/path-actions";
import { showProperties } from "../../../hooks/properties";
import { batch, openBatchFrom } from "../../../hooks/automations/batch";
import { reviewScope } from "../../../hooks/automations/scope/review-scope";
import { isSelected, keyOf, selectedNodes, startEdit, state, virtualRoot } from "../../../services/store/state";
import { menuItems, runMenuItem } from "../../../extensions/host";
import { menuIcon, closingItem, deleteItem, menuItem, separator, submenu, type Submenu } from "../../molecules/menu";
import { installMenuPopup } from "./menu-popup-host";
import { openMenuWith } from "./open-menu";
import { boardMenu, type MenuParts } from "./board-menu";
import { nativeBackgroundMenu } from "./native-menu";
import { folderFlagItems } from "./folder-flags";
import type { ViewPicker } from "../bars/toolbar";
import { allInSystem } from "../../../services/store/system-folders";
import { inSystem, type TreeNode } from "../../../services/ipc/types";

interface MenuRequest {
  node: TreeNode;
  // Set when the menu acts on a marked group; node is then the one that was clicked.
  nodes?: TreeNode[];
  x: number;
  y: number;
  folderOnly?: boolean;
}

interface NativeMenuRequest {
  parts: string[];
  x: number;
  y: number;
}

declare global {
  interface HTMLElementEventMap {
    "fm:node-menu": CustomEvent<MenuRequest>;
    "fm:native-menu": CustomEvent<NativeMenuRequest>;
  }
}

function dispatch(host: Element, detail: MenuRequest): void {
  host.dispatchEvent(new CustomEvent<MenuRequest>("fm:node-menu", { bubbles: true, detail }));
}

export function nodeContextMenu(ev: MouseEvent, node: TreeNode, host: Element): void {
  ev.preventDefault();
  // The view background listens too; an item's menu must not reach it.
  ev.stopPropagation();
  // Keyboard-originated contextmenu events carry button 0 and are handled on keydown.
  if (ev.button !== 2) return;
  // Right-clicking a marked item keeps the marks, so the menu acts on all of them.
  if (isSelected(keyOf(node.relParts)) && state.selectedKeys.length > 1) {
    dispatch(host, { node, nodes: selectedNodes(), x: ev.clientX, y: ev.clientY });
    return;
  }
  // The clicked item only shows its menu; the selection and the open columns stay where they are.
  if (ev.target instanceof Element) ev.target.closest("[data-key]")?.classList.add("menu-target");
  dispatch(host, { node, x: ev.clientX, y: ev.clientY });
}

// Background menu of the open folder; null (the storage root) has no menu.
export function folderContextMenu(ev: MouseEvent, folder: TreeNode | null, host: Element): void {
  ev.preventDefault();
  ev.stopPropagation();
  if (ev.button !== 2) return;
  const native = virtualRoot(state.virtual);
  // A native folder's own list has no node, so its menu is built from the root marker alone.
  if (!folder && native !== null) {
    host.dispatchEvent(new CustomEvent<NativeMenuRequest>("fm:native-menu", { bubbles: true, detail: { parts: [native], x: ev.clientX, y: ev.clientY } }));
    return;
  }
  if (!folder) return;
  // The background menu acts on its folder without selecting it, so the open columns stay put.
  dispatch(host, { node: folder, x: ev.clientX, y: ev.clientY, folderOnly: true });
}

export { openMenuWith };

export const isMenuKey = (ev: KeyboardEvent) => ev.key === "ContextMenu" || (ev.key === "F10" && ev.shiftKey);

export function menuKey(ev: KeyboardEvent, host: Element, node: TreeNode | null | undefined, anchor: string): boolean {
  if (!isMenuKey(ev)) return false;
  if (node) nodeMenuFromKey(host, node, host.querySelector(anchor));
  ev.preventDefault();
  return true;
}

export function nodeMenuFromKey(host: Element, node: TreeNode, anchor: Element | null): void {
  const r = (anchor ?? host).getBoundingClientRect();
  const nodes = isSelected(keyOf(node.relParts)) && state.selectedKeys.length > 1 ? selectedNodes() : undefined;
  dispatch(host, { node, nodes, x: r.left + 24, y: r.bottom });
}

// Several files of one review folder open its dry run, with the automations the folder runs ticked.
function batchItems(nodes: TreeNode[], action: ReturnType<typeof closingItem>): HTMLButtonElement[] {
  const scope = batch === null ? reviewScope() : null;
  const parent = (n: TreeNode): string => n.relParts.slice(0, -1).join("/");
  if (!scope?.review || scope.files.length !== nodes.length || !nodes.every((n) => n.file && parent(n) === parent(nodes[0] as TreeNode))) return [];
  const item = action("Open in batch", !state.busy, () => void openBatchFrom(scope));
  item.prepend(guiIcon("layout"));
  return [item];
}

// Items in Downloads only open and copy: nothing there is a storage node, and the files are not ours to change.
function downloadsMenu(nodes: TreeNode[], close: (restore?: boolean) => void): MenuParts {
  const action = closingItem(close);
  const [one] = nodes.length === 1 ? nodes : [];
  const copy = action("Copy", true, () => void putOnClipboard(nodes, false));
  const cut = action("Cut", true, () => void putOnClipboard(nodes, true));
  const del = deleteItem(close, true, () => void removeDownloads(nodes));
  copy.prepend(guiIcon("duplicate"));
  cut.prepend(guiIcon("cut"));
  if (!one) {
    const inBatch = batchItems(nodes, action);
    return { items: inBatch, subs: [], content: inBatch, quick: [cut, copy, del] };
  }
  const open = action(one.file ? "Open" : "Open folder location", one.actions.open, () => void openFolder(one));
  const copyPathItem = action("Copy path", one.actions.copyPath, () => void copyPath(one));
  const rename = menuItem("Rename", "menuitem", one.actions.rename, () => {
    close(false);
    startEdit(one.relParts);
  });
  rename.prepend(guiIcon("pencil"));
  const locate = one.file ? [revealItem(one, action)] : [];
  const properties = action("Properties", true, () => showProperties(one));
  return { items: [open, ...locate, copyPathItem, properties], subs: [], content: [open, ...locate, copyPathItem, separator(), properties], quick: [cut, copy, rename, del] };
}

// Shows the file in the system explorer with it selected inside its folder.
function revealItem(file: TreeNode, action: ReturnType<typeof closingItem>): HTMLButtonElement {
  return action("Open folder location", true, () => void revealNode(file.relParts).catch((e: unknown) => reportError("error", e)));
}

function nodeMenu(node: TreeNode, close: (restore?: boolean) => void): MenuParts {
  const action = closingItem(close);
  if (inSystem(node.relParts)) return downloadsMenu([node], close);
  const a = node.actions;

  const open = action(node.file ? "Open" : "Open folder location", a.open, () => void openFolder(node));
  const copyPathItem = action("Copy path", a.copyPath, () => void copyPath(node));
  const favorite = action(node.favorite ? "Remove from favorites" : "Add to favorites", a.favorite, () => void setFavorite(node, !node.favorite));
  favorite.prepend(guiIcon("starred"));
  favorite.classList.toggle("ctx-favorite-add", !node.favorite);
  const important = action(importantLabel(node.important), a.important, () => void setImportant([node], !node.important));
  important.prepend(guiIcon("important"));
  important.classList.toggle("ctx-important-add", !node.important);
  // Only worknodes are placed on the board, so the item is left out for other folders.
  const importantItems = isWorknode(node) ? [important] : [];
  const hide = action(node.hidden ? "Show element" : "Hide element", a.hideLink, () => void setLinkHidden(node, !node.hidden));
  // Only review links carry the action, so the item is left out everywhere else.
  const hideItems = a.hideLink ? [hide] : [];
  const rename = menuItem("Rename", "menuitem", a.rename, () => {
    close(false);
    startEdit(node.relParts);
  });
  // Ungated like Ctrl+C: the backend explains a refusal.
  const copy = action("Copy", true, () => void putOnClipboard([node], false));
  // The backend refuses a cut that is not allowed, such as a folder that holds no loose data.
  const cut = action("Cut", true, () => void putOnClipboard([node], true));
  const properties = action("Properties", true, () => showProperties(node));
  // A review link only opens its owner folder, so the actions that change the folder do not apply.
  if (node.linked) {
    copy.prepend(guiIcon("duplicate"));
    return { items: [open, copyPathItem, favorite, ...hideItems, properties], subs: [], content: [open, copyPathItem, favorite, ...hideItems, separator(), properties], quick: [copy] };
  }
  const shortcut = action("Create shortcut", true, () => void createShortcut(node));
  for (const [item, icon] of [[rename, "pencil"], [copy, "duplicate"], [cut, "cut"], [shortcut, "link"]] as const) item.prepend(guiIcon(icon));
  const openHere = action("Open", true, () => void openInApp(node));
  const newTab = action("Open in new tab", true, () => openTab(node.relParts));
  const splitTab = action("Open in split tab", true, () => void openInSplit(node));
  for (const [item, icon] of [[newTab, "add"], [splitTab, "split"]] as const) {
    item.classList.add("ctx-iconed");
    item.prepend(menuIcon(icon));
  }
  const shareItems = node.reserved || node.ghost ? [] : [shortcut];
  const fileItems = folderFlagItems(node, action);
  const typeChoices = TYPES.map(([base, label]) => {
    const item = menuItem(label, "menuitemradio", a.changeType, () => {
      close();
      void setType(node, base, node.status ?? "in-progress");
    }, "ctx-item ctx-iconed", node.nodeType?.base === base);
    const icon = kindIcon(base === "WKB" ? "wkb" : "folder");
    icon.classList.add("ctx-icon");
    item.prepend(icon);
    return item;
  });
  const statusChoices = STATUSES.map(([value, label]) => {
    const item = menuItem(label, "menuitemradio", a.editDetails, () => {
      close();
      void setDetails(node, value, null);
    }, `ctx-item ctx-status st-${value}`, node.status === value);
    item.replaceChildren(guiIcon(statusIcon(value)), label);
    return item;
  });
  // Rarely used actions sit one level down, so the everyday ones stay short to scan.
  const openIn = submenu("Open in", [newTab, splitTab], true);
  const subs: Submenu[] = [submenu("Change type", typeChoices, a.changeType)];
  if (node.nodeType?.base === "WKB") subs.push(submenu("Change status", statusChoices, a.editDetails));
  const del = deleteItem(close, a.delete, () => void remove(node));
  const hideElement = action("Hide element", a.hide, () => void hideNode(node));
  hideElement.prepend(guiIcon("hide"));

  // A file offers only the actions that apply to one file.
  if (node.file) {
    const revealFile = revealItem(node, action);
    return {
      items: [open, revealFile, copyPathItem, shortcut, properties],
      subs: [],
      content: [open, revealFile, copyPathItem, separator(), shortcut, separator(), properties],
      quick: [cut, copy, rename, del],
    };
  }

  const extras = menuItems().map((m) =>
    action(m.label, true, () => runMenuItem(m.extId, m.id, node)),
  );

  return {
    items: [openHere, open, openIn.trigger, copyPathItem, favorite, ...importantItems, ...hideItems, ...shareItems, ...subs.map((s) => s.trigger), ...fileItems, hideElement, ...extras, properties],
    subs: [openIn, ...subs],
    content: [
      openHere, open, openIn.element, copyPathItem, favorite, ...importantItems, ...hideItems, separator(),
      ...(shareItems.length > 0 ? [...shareItems, separator()] : []),
      ...subs.map((s) => s.element), ...fileItems, separator(),
      hideElement, ...(extras.length > 0 ? [separator(), ...extras] : []), separator(), properties,
    ],
    quick: [cut, copy, rename, del],
  };
}

// Owners come from the index asynchronously, so the flyout fills in after the menu is shown.
function ownerSubmenu(nodes: TreeNode[], close: () => void, enabled: boolean): Submenu {
  const sub = submenu("Change owner", [], enabled);
  suggestSearch("owner", "")
    .then((owners) => {
      // A worknode may have several owners, so each choice is ticked on its own and toggles only that owner.
      const items = knownOwners(owners.map((o) => o.value)).map((owner) => {
        const same = (o: string) => o.toLowerCase() === owner.toLowerCase();
        const all = nodes.every((n) => ownersOf(n).some(same));
        return menuItem(owner, "menuitemcheckbox", true, () => {
          close();
          void setOwners(nodes, (current) => (all ? current.filter((o) => !same(o)) : current.some(same) ? current : [...current, owner]));
        }, "ctx-item", all);
      });
      sub.choices.push(...items);
      sub.flyout.append(...items);
    })
    .catch((e: unknown) => reportError("warning", e));
  return sub;
}

// Worknode-only actions show only when every marked item is a worknode.
function worknodeItems(nodes: TreeNode[], close: () => void): { items: HTMLButtonElement[]; subs: Submenu[] } {
  const action = closingItem(close);
  if (!nodes.every(isWorknode)) return { items: [], subs: [] };
  const statusChoices = STATUSES.map(([value, label]) => {
    const item = menuItem(label, "menuitemradio", true, () => {
      close();
      void setManyDetails(nodes, value, null);
    }, `ctx-item ctx-status st-${value}`, nodes.every((n) => n.status === value));
    item.replaceChildren(guiIcon(statusIcon(value)), label);
    return item;
  });
  const editable = nodes.every((n) => n.actions.editDetails);
  const subs = [submenu("Change status", statusChoices, editable), ownerSubmenu(nodes, close, editable)];
  const on = !nodes.every((n) => n.important);
  const important = action(importantLabel(!on), nodes.every((n) => n.actions.important), () => void setImportant(nodes, on));
  important.prepend(guiIcon("important"));
  important.classList.toggle("ctx-important-add", on);
  return { items: [important], subs };
}

// Several marked items share Copy, Cut and Delete; Delete needs every one of them deletable.
function selectionMenu(nodes: TreeNode[], close: (restore?: boolean) => void): MenuParts {
  const action = closingItem(close);
  const favOn = !nodes.every((n) => n.favorite);
  const favorite = action(favOn ? "Add to favorites" : "Remove from favorites", nodes.every((n) => n.actions.favorite), () => void setFavorites(nodes, favOn));
  favorite.prepend(guiIcon("starred"));
  favorite.classList.toggle("ctx-favorite-add", favOn);
  const wkb = worknodeItems(nodes, close);
  const inBatch = batchItems(nodes, action);
  const hideElement = action("Hide elements", nodes.every((n) => n.actions.hide), () => void hideMany(nodes));
  hideElement.prepend(guiIcon("hide"));
  const copy = action("Copy", true, () => void putOnClipboard(nodes, false));
  const cut = action("Cut", true, () => void putOnClipboard(nodes, true));
  const del = deleteItem(close, nodes.every((n) => n.actions.delete), () => void removeMany(nodes));
  copy.prepend(guiIcon("duplicate"));
  cut.prepend(guiIcon("cut"));
  const subItems = wkb.subs.map((s) => s.trigger);
  return {
    items: [favorite, ...inBatch, ...wkb.items, ...subItems, hideElement],
    subs: wkb.subs,
    content: [
      favorite, ...inBatch, ...wkb.items, separator(),
      ...(wkb.subs.length > 0 ? [...wkb.subs.map((s) => s.element), separator()] : []),
      hideElement,
    ],
    quick: [cut, copy, del],
  };
}

function openMenu({ node, nodes, x, y, folderOnly }: MenuRequest, restoreFocus: () => void, views: ViewPicker): void {
  const group = nodes !== undefined && nodes.length > 1 ? nodes : null;
  const label = group ? `Actions for ${group.length} items` : `Actions for ${node.name}`;
  const downloads = allInSystem(group ?? [node]);
  openMenuWith(
    (close) => (group && downloads ? downloadsMenu(group, close) : folderOnly && downloads ? nativeBackgroundMenu(node.relParts, views, close) : folderOnly && !downloads ? boardMenu(node, views, close) : group ? selectionMenu(group, close) : nodeMenu(node, close)),
    label,
    x,
    y,
    restoreFocus,
  );
}

// The navigation pane only moves around, so its menu offers where to open a folder, never changes to it.
function navMenu(node: TreeNode, close: (restore?: boolean) => void): MenuParts {
  const action = closingItem(close);
  const openHere = action("Open", true, () => void openInApp(node));
  const location = action("Open folder location", node.actions.open, () => void openFolder(node));
  const newTab = action("Open in new tab", true, () => openTab(node.relParts));
  const splitTab = action("Open in split tab", true, () => void openInSplit(node));
  const copyPathItem = action("Copy path", node.actions.copyPath, () => void copyPath(node));
  const hide = action("Hide element", node.actions.hide, () => void hideNode(node));
  newTab.prepend(guiIcon("add"));
  splitTab.prepend(guiIcon("split"));
  hide.prepend(guiIcon("hide"));
  const properties = action("Properties", true, () => showProperties(node));
  const items = [openHere, location, newTab, splitTab, copyPathItem, hide, properties];
  return { items, subs: [], content: [openHere, location, separator(), newTab, splitTab, separator(), copyPathItem, separator(), hide, separator(), properties] };
}

export function installNavMenu(nav: HTMLElement, restoreFocus: () => void): void {
  nav.addEventListener("fm:node-menu", ({ detail }) => {
    if (detail.folderOnly) return;
    openMenuWith((close) => navMenu(detail.node, close), detail.node.name, detail.x, detail.y, restoreFocus);
  });
}

export function installContextMenu(host: HTMLElement, restoreFocus: () => void, views: ViewPicker): void {
  installMenuPopup();
  // Suppresses the WebView2 default menu everywhere except text fields, which keep copy and paste.
  document.addEventListener("contextmenu", (ev) => {
    const t = ev.target;
    if (t instanceof HTMLInputElement || t instanceof HTMLTextAreaElement || (t instanceof HTMLElement && t.isContentEditable)) return;
    ev.preventDefault();
  });
  host.addEventListener("fm:node-menu", (ev) => openMenu(ev.detail, restoreFocus, views));
  host.addEventListener("fm:native-menu", ({ detail }) => openMenuWith((close) => nativeBackgroundMenu(detail.parts, views, close), "Folder", detail.x, detail.y, restoreFocus));
}
