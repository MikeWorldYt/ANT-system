// Building blocks shared by the anchored dropdown, the status picker, the view popup and the node context menu.
import { el } from "../dom";
import { popIn, popOut } from "../../services/motion";
import { guiIcon, type GuiIcon } from "../atoms/gui-icons";

export const EDGE = 4;

export function menuItem(label: string, role: string, enabled: boolean, run: () => void, cls = "ctx-item", checked?: boolean): HTMLButtonElement {
  const b = el("button", { type: "button", role, tabindex: "-1", class: cls }, label);
  if (checked !== undefined) b.setAttribute("aria-checked", String(checked));
  if (!enabled) {
    b.setAttribute("aria-disabled", "true");
    b.title = "Not available for this item";
  }
  b.addEventListener("click", () => {
    if (enabled) run();
  });
  return b;
}

// The usual item closes the menu before it acts.
export const closingItem = (close: () => void) => (label: string, enabled: boolean, run: () => void) =>
  menuItem(label, "menuitem", enabled, () => {
    close();
    run();
  });

export function deleteItem(close: () => void, enabled: boolean, run: () => void): HTMLButtonElement {
  const b = menuItem("Delete", "menuitem", enabled, () => {
    close();
    run();
  }, "ctx-item danger");
  b.prepend(guiIcon("trash"));
  return b;
}

export function menuIcon(name: GuiIcon, flip = false): SVGElement {
  const icon = guiIcon(name);
  icon.classList.add("ctx-icon");
  if (flip) icon.classList.add("ctx-icon-flip");
  return icon;
}

export const separator = () => el("div", { class: "ctx-sep", role: "separator" });

// Arrow keys, Home and End wrap around the items; returns whether the key was one of them.
export function rove(items: HTMLElement[], ev: KeyboardEvent): boolean {
  const i = items.indexOf(document.activeElement as HTMLElement);
  const to = ev.key === "ArrowDown" ? i + 1 : ev.key === "ArrowUp" ? i - 1 : ev.key === "Home" ? 0 : ev.key === "End" ? items.length - 1 : null;
  if (to === null) return false;
  items[(to + items.length) % items.length]?.focus();
  ev.preventDefault();
  return true;
}

// One Tab stop for a strip of buttons: focus moves the stop, and the arrows plus Home/End walk the buttons; returns the stop setter.
export function roveStrip(host: HTMLElement, [prev, next]: [string, string], opts: { stops?: () => HTMLButtonElement[]; clamp?: boolean } = {}): (to: HTMLElement | null) => void {
  const buttons = () => [...host.querySelectorAll<HTMLButtonElement>("button")];
  const rove = (to: HTMLElement | null) => {
    for (const b of buttons()) b.tabIndex = b === to ? 0 : -1;
  };
  host.addEventListener("focusin", (ev) => {
    if (ev.target instanceof HTMLButtonElement) rove(ev.target);
  });
  host.addEventListener("keydown", (ev) => {
    if (ev.ctrlKey || ev.altKey || ev.metaKey || !(ev.target instanceof HTMLButtonElement) || ![prev, next, "Home", "End"].includes(ev.key)) return;
    const stops = opts.stops?.() ?? buttons();
    const i = ev.key === "Home" ? 0 : ev.key === "End" ? stops.length - 1 : stops.indexOf(ev.target) + (ev.key === next ? 1 : -1);
    const to = stops[opts.clamp ? Math.min(stops.length - 1, Math.max(0, i)) : (i + stops.length) % stops.length];
    if (!to) return;
    ev.preventDefault();
    ev.stopPropagation();
    to.focus();
    to.scrollIntoView({ block: "nearest", inline: "nearest" });
  });
  return rove;
}

export function roveRow(items: HTMLElement[], ev: KeyboardEvent): boolean {
  const i = items.indexOf(document.activeElement as HTMLElement);
  const step = ev.key === "ArrowRight" ? 1 : ev.key === "ArrowLeft" ? -1 : 0;
  if (i < 0 || step === 0) return false;
  items[(i + step + items.length) % items.length]?.focus();
  ev.preventDefault();
  return true;
}

// The everyday actions sit as icons in one row above the list, as in Windows 11; the tooltip names each with its shortcut.
export function quickRow(items: HTMLButtonElement[]): HTMLElement {
  for (const b of items) if (!b.hasAttribute("title")) b.dataset.tip ??= b.textContent?.trim() ?? "";
  return el("div", { class: "ctx-quick", role: "group", "aria-label": "Quick actions" }, ...items);
}

// Shortens the visible label while the tooltip and the accessible name keep the full one; call before adding the icon.
export function captioned(b: HTMLButtonElement, caption: string): void {
  const full = b.textContent?.trim() ?? "";
  b.dataset.tip = full;
  b.setAttribute("aria-label", full);
  b.textContent = caption;
}

export const focusInitial = (items: HTMLElement[]) => (items.find((b) => b.getAttribute("aria-checked") === "true") ?? items[0])?.focus();

// A window pushed past the screen's work area hides its lower part, so a menu only counts the part the user can see.
const visibleBottom = (): number => Math.min(window.innerHeight, screen.availHeight + ((screen as Screen & { availTop?: number }).availTop ?? 0) - window.screenY - (window.outerHeight - window.innerHeight));

// The menu must already be in the document so it can be measured.
export function place(menu: HTMLElement, x: number, y: number): void {
  // A blurred dialog becomes the containing block of its fixed menus, so the menu's own origin is where left and top count from.
  menu.style.left = "0px";
  menu.style.top = "0px";
  const { width, height, left: originX, top: originY } = menu.getBoundingClientRect();
  // Past an edge it opens from its other corner, as native menus do, instead of sliding under the pointer.
  const left = x + width > window.innerWidth - EDGE && x - width >= EDGE ? x - width : x;
  const bottom = visibleBottom();
  const top = y + height > bottom - EDGE && y - height >= EDGE ? y - height : y;
  menu.style.left = `${Math.max(EDGE, Math.min(left, window.innerWidth - width - EDGE)) - originX}px`;
  menu.style.top = `${Math.max(EDGE, Math.min(top, bottom - height - EDGE)) - originY}px`;
}

// Under the anchor when it fits, else above it as long as that stays on screen.
export function placeUnder(popup: HTMLElement, anchor: DOMRect): void {
  const { height } = popup.getBoundingClientRect();
  const below = anchor.bottom + EDGE;
  place(popup, anchor.left, below + height <= visibleBottom() || anchor.top - EDGE - height < EDGE ? below : anchor.top - EDGE - height);
}

export function autoDismiss(inside: (target: Node) => boolean, dismiss: (restore: boolean) => void, onBlur = false): () => void {
  const outside = (ev: Event) => {
    if (!inside(ev.target as Node)) dismiss(false);
  };
  const resized = () => dismiss(true);
  const blurred = () => dismiss(false);
  document.addEventListener("pointerdown", outside, true);
  window.addEventListener("resize", resized);
  if (onBlur) window.addEventListener("blur", blurred);
  return () => {
    document.removeEventListener("pointerdown", outside, true);
    window.removeEventListener("resize", resized);
    window.removeEventListener("blur", blurred);
  };
}

export interface Submenu {
  element: HTMLElement;
  trigger: HTMLButtonElement;
  flyout: HTMLElement;
  choices: HTMLButtonElement[];
  open(): void;
  close(): void;
  onKey(ev: KeyboardEvent): void;
}

let flyoutCount = 0;

// A trigger row that opens its choices in a flyout beside it, so long option lists stay out of the main menu.
export function submenu(label: string, choices: HTMLButtonElement[], enabled: boolean): Submenu {
  const trigger = menuItem(label, "menuitem", enabled, () => open(), "ctx-item ctx-sub-trigger");
  trigger.setAttribute("aria-haspopup", "menu");
  trigger.setAttribute("aria-expanded", "false");
  trigger.append(guiIcon("chevronRight"));
  const flyout = el("div", { id: `ctx-flyout-${++flyoutCount}`, class: "ctx-menu ctx-flyout", role: "menu", "aria-label": label }, ...choices);
  flyout.hidden = true;
  // The flyout is placed beside the menu, not inside it, so a blurred menu neither clips nor offsets it; aria-owns keeps the tree.
  const element = el("div", { class: "ctx-sub", "aria-owns": flyout.id }, trigger);
  trigger.setAttribute("aria-controls", flyout.id);

  function open(): void {
    if (!enabled) return;
    flyout.hidden = false;
    trigger.setAttribute("aria-expanded", "true");
    const t = trigger.getBoundingClientRect();
    const { width } = flyout.getBoundingClientRect();
    place(flyout, t.right + width + EDGE <= window.innerWidth ? t.right : t.left - width, t.top - 4);
  }
  function close(): void {
    flyout.hidden = true;
    trigger.setAttribute("aria-expanded", "false");
  }
  return { element, trigger, flyout, choices, open, close, onKey: flyoutKeys(trigger, choices, close) };
}

// Left or Escape steps back to the trigger; the other arrows rove the choices.
export function flyoutKeys(trigger: HTMLButtonElement, choices: HTMLButtonElement[], close: () => void): (ev: KeyboardEvent) => void {
  return (ev) => {
    if (ev.key === "ArrowLeft" || ev.key === "Escape") {
      close();
      trigger.focus();
    } else if (!rove(choices, ev)) return;
    ev.preventDefault();
    ev.stopPropagation();
  };
}

// Shows a popup that belongs to its anchor; the returned close runs once, and an outside press or a resize also calls it.
// Inside a modal the popup must join the dialog, since the body sits under the top layer.
export function openPopup(anchor: HTMLElement, popup: HTMLElement, position: () => void, onClose: () => void): (restore?: boolean) => void {
  (anchor.closest("dialog") ?? document.body).append(popup);
  position();
  // Breadcrumb lists unfold with their own motion; every other popup grows from its button's near edge.
  const animated = !popup.classList.contains("ctx-compact");
  if (animated) {
    const a = anchor.getBoundingClientRect();
    const below = popup.getBoundingClientRect().top >= a.top + a.height / 2;
    popIn(popup, a.left + a.width / 2, below ? a.bottom : a.top);
  }
  let open = true;
  const close = (restore = true): void => {
    if (!open) return;
    open = false;
    onClose();
    if (animated) popOut(popup);
    else popup.remove();
    stopWatching();
    anchor.setAttribute("aria-expanded", "false");
    if (restore) anchor.focus();
  };
  const stopWatching = autoDismiss((t) => popup.contains(t) || anchor.contains(t), close);
  anchor.setAttribute("aria-expanded", "true");
  return close;
}

// A click toggles the popup; the given keys open it from the anchor.
export function popupTrigger(anchor: HTMLElement, keys: string[], closer: () => ((restore?: boolean) => void) | null, open: () => void): void {
  anchor.addEventListener("click", () => {
    const close = closer();
    if (close) close();
    else open();
  });
  anchor.addEventListener("keydown", (ev) => {
    if (!keys.includes(ev.key) || closer()) return;
    ev.preventDefault();
    open();
  });
}
