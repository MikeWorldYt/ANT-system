// Tooltips inside the menu popup window: the app's tooltip module pulls in the whole app, so each button arrives with its tip and keys.
import { el } from "../../dom";

const DELAY_MS = 400;
const GAP = 6;

const tip = el("div", { class: "app-tooltip", role: "tooltip", "aria-hidden": "true" });
let owner: HTMLElement | null = null;
let timer: number | undefined;

export function hideTip(): void {
  window.clearTimeout(timer);
  owner = null;
  tip.classList.remove("shown");
}

// toStyle turns rect pixels into the pixels a fixed element's left and top are given in.
function show(target: HTMLElement, toStyle: (px: number) => number): void {
  const text = target.dataset.tip ?? "";
  if (!text || !target.isConnected) return;
  const keys = target.dataset.tipKeys?.split("\n") ?? [];
  tip.replaceChildren(el("span", { class: "app-tooltip-text" }, text), ...(keys.length > 0 ? [el("span", { class: "app-tooltip-keys" }, ...keys.map((k) => el("kbd", {}, k)))] : []));
  tip.classList.add("shown");
  const r = target.getBoundingClientRect();
  const t = tip.getBoundingClientRect();
  const view = document.documentElement.getBoundingClientRect();
  const below = r.bottom + GAP + t.height <= view.height;
  const top = below ? r.bottom + GAP : r.top - GAP - t.height;
  const left = Math.min(Math.max(4, r.left + r.width / 2 - t.width / 2), view.width - t.width - 4);
  Object.assign(tip.style, { top: `${toStyle(Math.max(4, top))}px`, left: `${toStyle(left)}px` });
}

function enter(target: HTMLElement | null, toStyle: (px: number) => number): void {
  if (target === owner) return;
  hideTip();
  if (!target) return;
  owner = target;
  timer = window.setTimeout(() => show(target, toStyle), DELAY_MS);
}

export function installPopupTips(toStyle: (px: number) => number): void {
  document.body.append(tip);
  const tipped = (node: EventTarget | null) => (node instanceof Element ? node.closest<HTMLElement>("[data-tip]") : null);
  document.addEventListener("mousemove", (ev) => enter(tipped(ev.target), toStyle), { passive: true });
  document.addEventListener("focusin", (ev) => {
    const t = tipped(ev.target);
    if (t?.matches(":focus-visible")) enter(t, toStyle);
  });
  document.addEventListener("focusout", hideTip);
  document.addEventListener("pointerdown", hideTip, true);
  document.addEventListener("keydown", hideTip, true);
  document.addEventListener("scroll", hideTip, true);
  document.documentElement.addEventListener("mouseleave", hideTip);
}
