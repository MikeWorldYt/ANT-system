// Opens a context menu built from MenuParts: in the popup window when it can, else inside the page.
import { el } from "../../dom";
import { popIn, popOut } from "../../../services/motion";
import { menuKeys } from "../tooltip/tooltip";
import { autoDismiss, place, quickRow } from "../../molecules/menu";
import { wireMenu, type MenuShape } from "./menu-wiring";
import { showInPopup } from "./menu-popup-host";
import type { MenuParts } from "./board-menu";

let dismissOpen: (() => void) | null = null;

export function openMenuWith(build: (close: (restore?: boolean) => void) => MenuParts, label: string, x: number, y: number, restoreFocus: () => void): void {
  dismissOpen?.();
  // The item a right-click marked keeps its outline only while its own menu is open.
  const marked = [...document.querySelectorAll(".menu-target")];
  let finish: (restore?: boolean, focus?: boolean) => void = () => undefined;
  const { items, subs, content, quick = [] } = build((restore = true) => finish(restore));
  for (const item of [...items, ...subs.flatMap((s) => s.choices)]) {
    const keys = subs.some((s) => s.trigger === item) ? [] : menuKeys(item.textContent?.trim() ?? "");
    if (keys.length > 0) item.append(el("span", { class: "app-tooltip-keys ctx-keys", "aria-hidden": "true" }, ...keys.map((k) => el("kbd", {}, k))));
  }
  subs.forEach((s) => s.flyout.classList.add("ctx-glass"));
  const menu = el("div", { class: "ctx-menu ctx-node ctx-glass", role: "menu", "aria-label": label }, ...(quick.length > 0 ? [quickRow(quick)] : []), ...content);
  const shape: MenuShape = { menu, items, subs, quick };
  const dismiss = () => finish(false, false);
  const done = (restore: boolean) => {
    marked.forEach((t) => t.classList.remove("menu-target"));
    if (dismissOpen === dismiss) dismissOpen = null;
    if (restore) restoreFocus();
  };
  const inWindow = () => (finish = mountInWindow(shape, x, y, done, true));
  finish = showInPopup(shape, x, y, done, inWindow) ?? mountInWindow(shape, x, y, done);
  dismissOpen = dismiss;
}

// A popup that shows after the fallback took over steals the focus for a moment and hands it back.
const LATE_BLUR_MS = 300;

// The fallback when the popup window is unavailable or the tour needs the menu in the page; `late` when it replaces a popup that failed on the way.
function mountInWindow(shape: MenuShape, x: number, y: number, done: (restore: boolean) => void, late = false): (restore?: boolean) => void {
  const { menu, items, subs, quick } = shape;
  const flyouts = subs.map((s) => s.flyout);
  let open = true;
  const close = (restore = true): void => {
    if (!open) return;
    open = false;
    popOut(menu);
    flyouts.forEach((f) => (f.hidden ? f.remove() : popOut(f)));
    stopWatching();
    window.removeEventListener("blur", lateBlur);
    done(restore);
  };
  const lateBlur = () => window.setTimeout(() => {
    if (!document.hasFocus()) close(false);
  }, LATE_BLUR_MS);
  const inMenu = wireMenu(shape, close);
  document.body.append(menu, ...flyouts);
  place(menu, x, y);
  popIn(menu, x, y);
  const stopWatching = autoDismiss(inMenu, close, !late);
  if (late) window.addEventListener("blur", lateBlur);
  (items[0] ?? quick[0])?.focus();
  return close;
}
