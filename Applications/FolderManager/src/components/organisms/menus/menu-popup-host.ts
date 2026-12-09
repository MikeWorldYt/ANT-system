// Shows a context menu in its own borderless window so it can reach past the app's edges like a native one; the real buttons stay here and a pick clicks them.
import { getCurrentWindow } from "@tauri-apps/api/window";
import { animationsOn } from "../../../services/motion";
import { prepareMenuPopup } from "../../../services/ipc/api";
import { autoDismiss } from "../../molecules/menu";
import { menuKeys } from "../tooltip/tooltip";
import { reportError } from "../bars/status-line";
import { toTree, type DomTree } from "./menu-tree";
import { CLOSE, CLOSED, FAILED, OPEN, PICK, PING, READY, SHOWN, UPDATE, onMenuEvent, toPopup, viewportPerRect, type MenuClosed, type MenuFailed, type MenuOpen, type MenuPick } from "./menu-popup-protocol";
import type { MenuShape } from "./menu-wiring";

const PREPARE_DELAY_MS = 1500;
const SHOW_WAIT_MS = 1500;
const RETURN_MS = 1000;

interface Session {
  id: number;
  buttons: HTMLElement[];
  shown(): void;
  ended(restore: boolean): void;
  dismiss(): void;
  failed(): void;
}

const MAX_FAILURES = 2;

let ready = false;
// A popup that keeps failing stays out of use for the session, so every later menu opens at once in the window.
let broken = false;
let failures = 0;
let preparing = false;
let seq = 0;
let current: Session | null = null;
let endedAt = 0;

export const returningFromMenu = (): boolean => current !== null || Date.now() - endedAt < RETURN_MS;

const warn = (e: unknown) => reportError("warning", e, "Menu window");

function prepare(): void {
  if (ready || broken || preparing || document.body.classList.contains("touring")) return;
  preparing = true;
  prepareMenuPopup()
    .then(() => toPopup(PING))
    .catch(warn)
    .finally(() => (preparing = false));
}

export function installMenuPopup(): void {
  const win = getCurrentWindow();
  Promise.all([
    onMenuEvent(READY, () => (ready = !broken)),
    onMenuEvent<{ id: number }>(SHOWN, ({ id }) => current?.id === id && current.shown()),
    onMenuEvent<MenuPick>(PICK, ({ id, index }) => current?.id === id && current.buttons[index]?.click()),
    onMenuEvent<MenuClosed>(CLOSED, ({ id, restore }) => current?.id === id && current.ended(restore)),
    onMenuEvent<MenuFailed>(FAILED, ({ id, message }) => {
      warn(message);
      if (current?.id === id) current.failed();
    }),
    // Moving, resizing or minimizing the app leaves the menu pointing at nothing.
    win.onMoved(() => current?.dismiss()),
    win.onResized(() => current?.dismiss()),
  ])
    .then(() => window.setTimeout(prepare, PREPARE_DELAY_MS))
    .catch(warn);
}

function look(): MenuOpen["look"] {
  const root = document.documentElement;
  return { css: root.style.cssText, theme: root.dataset.theme ?? "", classes: [...root.classList], motion: animationsOn() };
}

// Null when the popup cannot take this menu, so the caller shows it in the window; fallback runs if the popup fails on the way.
export function showInPopup(shape: MenuShape, x: number, y: number, done: (restore: boolean) => void, fallback: () => void): ((restore?: boolean, focus?: boolean) => void) | null {
  if (!ready || broken || document.body.classList.contains("touring")) {
    prepare();
    return null;
  }
  const { menu, items, subs, quick } = shape;
  const flyouts = subs.map((s) => s.flyout);
  const id = ++seq;
  const buttons: HTMLElement[] = [];
  // The popup has no tooltip table, so each tip travels with its keys; a title becomes a tip as the app's tooltips do it.
  const index = (root: Element) => {
    for (const b of root.querySelectorAll<HTMLElement>("button")) {
      if (b.dataset.mi !== undefined) continue;
      b.dataset.mi = String(buttons.push(b) - 1);
      const title = b.getAttribute("title");
      if (title) {
        b.dataset.tip = title;
        b.removeAttribute("title");
        if (!b.hasAttribute("aria-label")) b.setAttribute(b.textContent?.trim() ? "aria-description" : "aria-label", title);
      }
      const keys = b.dataset.tip ? menuKeys(b.dataset.tip) : [];
      if (keys.length > 0) b.dataset.tipKeys = keys.join("\n");
    }
  };
  [menu, ...flyouts].forEach(index);
  const at = (b: HTMLElement) => Number(b.dataset.mi);
  const tree = (node: Element): DomTree => toTree(node) ?? {};
  const scale = viewportPerRect() * window.devicePixelRatio;
  const request: MenuOpen = {
    id,
    menu: tree(menu),
    flyouts: flyouts.map(tree),
    items: items.map(at),
    quick: quick.map(at),
    subs: subs.map((s, i) => ({ trigger: at(s.trigger), flyout: i })),
    anchor: { x: x * scale, y: y * scale },
    look: look(),
  };
  // Owners and other late choices arrive after the menu is up, so a flyout that fills in is sent again.
  const watchers = flyouts.map((f, i) => {
    const watcher = new MutationObserver(() => {
      index(f);
      toPopup(UPDATE, { id, flyout: i, tree: tree(f) }).catch(warn);
    });
    watcher.observe(f, { childList: true });
    return watcher;
  });
  let state: "opening" | "open" | "closed" = "opening";
  const timer = window.setTimeout(() => session.failed(), SHOW_WAIT_MS);
  // The popup holds the keyboard; this only catches Escape when the system kept the focus here.
  const onKey = (ev: KeyboardEvent) => {
    if (ev.key !== "Escape") return;
    ev.preventDefault();
    ev.stopPropagation();
    end(true, false, true);
  };

  function stop(): void {
    state = "closed";
    endedAt = Date.now();
    window.clearTimeout(timer);
    watchers.forEach((w) => w.disconnect());
    stopWatching();
    document.removeEventListener("keydown", onKey, true);
    if (current === session) current = null;
  }
  function end(restore: boolean, focus: boolean, tell: boolean): void {
    if (state === "closed") return;
    stop();
    if (tell) toPopup(CLOSE, { id, focus }).catch(warn);
    done(restore);
  }
  const session: Session = {
    id,
    buttons,
    shown: () => {
      window.clearTimeout(timer);
      failures = 0;
      if (state === "opening") state = "open";
    },
    ended: (restore) => end(restore, false, false),
    dismiss: () => end(false, false, true),
    failed: () => {
      if (state !== "opening") return;
      broken = ++failures >= MAX_FAILURES;
      ready = false;
      stop();
      // A popup that still shows after this takes the keyboard, so it hands it back to the menu shown here instead.
      toPopup(CLOSE, { id, focus: true }).catch(warn);
      fallback();
      prepare();
    },
  };
  current = session;
  // Nothing of the menu lives in this page, so any press here is outside it.
  const stopWatching = autoDismiss(() => false, (restore) => end(restore, false, true));
  document.addEventListener("keydown", onKey, true);
  toPopup(OPEN, request).catch((e: unknown) => {
    warn(e);
    session.failed();
  });
  // A pick hands the keyboard back to the app, so whatever the item opens can take it.
  return (restore = true, focus = true) => end(restore, focus, true);
}
