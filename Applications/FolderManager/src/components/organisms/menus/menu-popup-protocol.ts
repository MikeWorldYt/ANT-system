// What the main window and the menu popup window tell each other, so both sides agree on names and payloads.
import { emitTo, listen } from "@tauri-apps/api/event";
import type { DomTree } from "./menu-tree";

export const POPUP_LABEL = "menu-popup";

// Main to popup.
export const OPEN = "fm://menu-open";
export const UPDATE = "fm://menu-update";
export const CLOSE = "fm://menu-close";
export const PING = "fm://menu-ping";
// Popup to main.
export const READY = "fm://menu-ready";
export const SHOWN = "fm://menu-shown";
export const PICK = "fm://menu-pick";
export const CLOSED = "fm://menu-closed";
export const FAILED = "fm://menu-failed";

export interface MenuLook {
  css: string;
  theme: string;
  classes: string[];
  motion: boolean;
}

export interface MenuOpen {
  id: number;
  menu: DomTree;
  flyouts: DomTree[];
  items: number[];
  quick: number[];
  subs: { trigger: number; flyout: number }[];
  // Physical pixels from the main window's client corner.
  anchor: { x: number; y: number };
  look: MenuLook;
}

export interface MenuUpdate {
  id: number;
  flyout: number;
  tree: DomTree;
}

export interface MenuClose {
  id: number;
  focus: boolean;
}

export interface MenuPick {
  id: number;
  index: number;
}

export interface MenuClosed {
  id: number;
  restore: boolean;
}

export interface MenuFailed {
  id: number;
  message: string;
}

export const toPopup = <T>(event: string, payload?: T) => emitTo(POPUP_LABEL, event, payload);
export const toMain = <T>(event: string, payload?: T) => emitTo("main", event, payload);
export const onMenuEvent = <T>(event: string, fn: (payload: T) => void) => listen<T>(event, (ev) => fn(ev.payload));

// Whether rects and event coordinates include the root's CSS zoom differs between engines, so a probe measures how many on-screen CSS pixels one rect pixel covers.
export function viewportPerRect(): number {
  const probe = document.createElement("div");
  probe.style.cssText = "position:fixed;left:0;top:0;width:100px;height:1px;visibility:hidden;pointer-events:none";
  document.body.append(probe);
  const width = probe.getBoundingClientRect().width;
  probe.remove();
  const zoom = parseFloat(document.documentElement.style.zoom) || 1;
  return width > 0 ? (100 * zoom) / width : 1;
}
