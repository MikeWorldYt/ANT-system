// The borderless window that shows context menus past the app's edges: it rebuilds the menu the main window sent and sends picks back.
import "../../../styles/index.css";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { animationsOn, popIn, popOut, reducedMotion, setAnimationsOn } from "../../../services/motion";
import { EDGE, flyoutKeys, type Submenu } from "../../molecules/menu";
import { focusMainWindow, hideMenuPopup, menuPopupScreen, passMenuClicks, placeMenuPopup } from "../../../services/ipc/api";
import type { MenuScreen } from "../../../services/ipc/types";
import { fromTree } from "./menu-tree";
import { wireMenu } from "./menu-wiring";
import { anchorOf, areaOf, around, beside, physical, placeAt, type Box } from "./menu-popup-place";
import { hideTip, installPopupTips } from "./menu-popup-tip";
import { CLOSE, CLOSED, FAILED, OPEN, PICK, PING, READY, SHOWN, UPDATE, onMenuEvent, toMain, viewportPerRect, type MenuClose, type MenuLook, type MenuOpen, type MenuUpdate } from "./menu-popup-protocol";

// Room around the menus for their shadow; a press there counts as outside.
const PAD = 12;
// popOut's shrink plus a frame, so the hidden window keeps no picture of the old menu.
const OUT_MS = 140;

interface Session {
  id: number;
  screen: MenuScreen;
  menu: HTMLElement;
  menuBox: Box;
  flyouts: HTMLElement[];
  subs: Submenu[];
  // On-screen CSS pixels per rect pixel, and the root zoom that scales style pixels.
  k: number;
  zoom: number;
  origin: { x: number; y: number };
  inMenu: (t: Node | null) => boolean;
  closing: boolean;
}

let layer: HTMLElement = document.body;
let session: Session | null = null;
// The newest menu asked for; negative once main took it back before it showed.
let latest = 0;
let queue: Promise<unknown> = Promise.resolve();

const describe = (e: unknown): string => (typeof e === "object" && e !== null && "message" in e ? String(e.message) : String(e));

function failed(id: number, e: unknown): void {
  toMain(FAILED, { id, message: describe(e) }).catch((err: unknown) => console.error("Menu window:", describe(e), describe(err)));
}

// Window calls run one after another, so a hide never overtakes the show that follows it.
function serial(job: () => Promise<unknown>, id: number): void {
  queue = queue.then(job).catch((e: unknown) => {
    failed(id, e);
    // A menu whose window call failed is taken down, so the clear window never stays up over the screen.
    if (session?.id === id) closeHere(session, false, false);
  });
}

function boxOf(s: Session, node: Element): Box {
  const r = node.getBoundingClientRect();
  return { left: r.left * s.k + s.origin.x, top: r.top * s.k + s.origin.y, width: r.width * s.k, height: r.height * s.k };
}

function put(s: Session, node: HTMLElement, b: Box): void {
  node.style.left = `${(b.left - s.origin.x) / s.zoom}px`;
  node.style.top = `${(b.top - s.origin.y) / s.zoom}px`;
}

function flyBox(s: Session, trigger: HTMLElement, flyout: HTMLElement): Box {
  const r = flyout.getBoundingClientRect();
  return beside(boxOf(s, trigger), { width: r.width * s.k, height: r.height * s.k }, s.screen);
}

// The window covers only the menu and its open flyout, so it never sits over more of the screen than it shows; each run reads the state it finds, so the last one wins.
function relayout(s: Session): void {
  serial(async () => {
    if (session !== s || s.closing) return;
    const open = s.subs.find((sub) => !sub.flyout.hidden);
    const fly = open ? flyBox(s, open.trigger, open.flyout) : null;
    const bounds = around(fly ? [s.menuBox, fly] : [s.menuBox], PAD);
    const moved = bounds.left !== s.origin.x || bounds.top !== s.origin.y;
    const apply = () => {
      s.origin = { x: bounds.left, y: bounds.top };
      put(s, s.menu, s.menuBox);
      if (open && fly) put(s, open.flyout, fly);
    };
    // Growing right or down keeps the corner, so the content may move first; a new corner waits for the window, so the menu does not jump inside it.
    if (!moved) apply();
    await placeMenuPopup(physical(bounds, s.screen), false);
    if (moved) apply();
  }, s.id);
}

function makeSub(s: Session, trigger: HTMLButtonElement, flyout: HTMLElement): Submenu {
  const choices = [...flyout.querySelectorAll<HTMLButtonElement>("button")];
  const enabled = trigger.getAttribute("aria-disabled") !== "true";
  const close = () => {
    if (flyout.hidden) return;
    flyout.hidden = true;
    trigger.setAttribute("aria-expanded", "false");
    relayout(s);
  };
  // Placed at once, even where the window has not grown yet, so the keyboard can focus a choice before the window catches up.
  const open = () => {
    if (!enabled || !flyout.hidden) return;
    flyout.hidden = false;
    trigger.setAttribute("aria-expanded", "true");
    put(s, flyout, flyBox(s, trigger, flyout));
    relayout(s);
  };
  trigger.addEventListener("click", open);
  return { element: trigger.parentElement ?? trigger, trigger, flyout, choices, open, close, onKey: flyoutKeys(trigger, choices, close) };
}

function applyLook(look: MenuLook): void {
  const root = document.documentElement;
  root.style.cssText = look.css;
  root.dataset.theme = look.theme;
  root.className = [...look.classes, "menu-popup-window"].join(" ");
  if (animationsOn() !== look.motion) setAnimationsOn(look.motion);
}

async function open(req: MenuOpen): Promise<void> {
  // A menu main took back before it showed hides the window; one a newer menu replaced leaves the window to it.
  const dropped = () => (latest === -req.id ? hideMenuPopup() : undefined);
  if (req.id !== latest) return dropped();
  const screen = await menuPopupScreen(req.anchor.x, req.anchor.y);
  if (req.id !== latest) return dropped();
  applyLook(req.look);
  const menu = fromTree(req.menu) as HTMLElement;
  const flyouts = req.flyouts.map((t) => fromTree(t) as HTMLElement);
  layer.replaceChildren(menu, ...flyouts);
  const zoom = parseFloat(document.documentElement.style.zoom) || 1;
  const k = viewportPerRect();
  // Only a menu taller than the monitor scrolls.
  const cap = `${(areaOf(screen).height - 2 * EDGE) / zoom}px`;
  [menu, ...flyouts].forEach((m) => (m.style.maxHeight = cap));
  const button = (i: number) => layer.querySelector<HTMLButtonElement>(`button[data-mi="${i}"]`);
  const found = (ids: number[]) => ids.map(button).filter((b): b is HTMLButtonElement => b !== null);
  const r = menu.getBoundingClientRect();
  const a = anchorOf(screen);
  const menuBox = placeAt({ width: r.width * k, height: r.height * k }, a.x, a.y, screen);
  const bounds = around([menuBox], PAD);
  const s: Session = { id: req.id, screen, menu, menuBox, flyouts, subs: [], k, zoom, origin: { x: bounds.left, y: bounds.top }, inMenu: () => false, closing: false };
  s.subs = req.subs.flatMap(({ trigger, flyout }) => {
    const t = button(trigger);
    const f = flyouts[flyout];
    return t && f ? [makeSub(s, t, f)] : [];
  });
  const items = found(req.items);
  const quick = found(req.quick);
  s.inMenu = wireMenu({ menu, items, subs: s.subs, quick }, () => closeHere(s, true, true));
  put(s, menu, menuBox);
  session = s;
  popIn(menu, (a.x - s.origin.x) / k, (a.y - s.origin.y) / k);
  (items[0] ?? quick[0])?.focus();
  await placeMenuPopup(physical(bounds, screen), true);
  if (req.id !== latest) return dismantle(s, false);
  await toMain(SHOWN, { id: s.id });
}

function update({ id, flyout, tree }: MenuUpdate): void {
  const s = session;
  const target = s?.flyouts[flyout];
  const sub = s?.subs.find((x) => x.flyout === target);
  if (!s || s.id !== id || s.closing || !target || !sub) return;
  const fresh = fromTree(tree);
  target.replaceChildren(...fresh.childNodes);
  sub.choices.splice(0, sub.choices.length, ...target.querySelectorAll<HTMLButtonElement>("button"));
  if (!target.hidden) relayout(s);
}

function dismantle(s: Session, focus: boolean): void {
  if (s.closing) return;
  s.closing = true;
  hideTip();
  // Clicks pass through the shrinking menu to what lies under it; the next show takes them again.
  serial(() => passMenuClicks(true), s.id);
  // The app takes the keyboard back at once; the window only goes once the menu has shrunk away.
  if (focus) serial(focusMainWindow, s.id);
  s.flyouts.forEach((f) => (f.hidden ? f.remove() : popOut(f)));
  popOut(s.menu);
  window.setTimeout(() => {
    if (session === s) session = null;
    // Decided when the hide's turn comes, after any newer open ahead of it: only a live menu keeps the window.
    serial(async () => {
      if (!session || session.closing) await hideMenuPopup();
    }, s.id);
  }, reducedMotion() ? 0 : OUT_MS);
}

function closeHere(s: Session, restore: boolean, focus: boolean): void {
  if (s.closing) return;
  toMain(CLOSED, { id: s.id, restore }).catch((e: unknown) => failed(s.id, e));
  dismantle(s, focus);
}

function blurred(): void {
  if (session) closeHere(session, false, false);
}

function pick(ev: MouseEvent): void {
  const s = session;
  const b = ev.target instanceof Element ? ev.target.closest<HTMLButtonElement>("button[data-mi]") : null;
  if (!s || s.closing || !b || b.getAttribute("aria-disabled") === "true" || b.hasAttribute("aria-haspopup")) return;
  toMain(PICK, { id: s.id, index: Number(b.dataset.mi) }).catch((e: unknown) => failed(s.id, e));
}

export function mountMenuPopup(): void {
  const host = document.querySelector<HTMLDivElement>("#app");
  if (!host) throw new Error("Missing #app mount point");
  layer = host;
  document.documentElement.classList.add("menu-popup-window");
  installPopupTips((px) => (session ? (px * session.k) / session.zoom : px));
  layer.addEventListener("click", pick);
  document.addEventListener("contextmenu", (ev) => ev.preventDefault());
  document.addEventListener("pointerdown", (ev) => {
    const s = session;
    if (s && !s.inMenu(ev.target as Node)) closeHere(s, false, true);
  }, true);
  window.addEventListener("blur", blurred);
  Promise.all([
    onMenuEvent<MenuOpen>(OPEN, (req) => {
      latest = req.id;
      serial(() => open(req), req.id);
    }),
    // Queued behind the open, so choices that fill in early are not lost.
    onMenuEvent<MenuUpdate>(UPDATE, (u) => serial(async () => update(u), u.id)),
    onMenuEvent<MenuClose>(CLOSE, ({ id, focus }) => {
      if (session?.id === id) dismantle(session, focus);
      else if (latest === id) latest = -id;
    }),
    onMenuEvent(PING, () => void toMain(READY).catch((e: unknown) => failed(0, e))),
    getCurrentWindow().onFocusChanged(({ payload }) => {
      if (!payload) blurred();
    }),
    // Alt+F4 closes the menu as Escape does; the window itself stays for the next menu.
    getCurrentWindow().onCloseRequested((ev) => {
      ev.preventDefault();
      if (session) closeHere(session, true, true);
    }),
  ])
    .then(() => toMain(READY))
    .catch((e: unknown) => failed(0, e));
}
