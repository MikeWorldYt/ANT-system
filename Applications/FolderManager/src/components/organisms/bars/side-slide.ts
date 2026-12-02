// Width slides of the side panel, its icon rail and the navigation pane: they narrow or widen while they fade, so nothing reflows in view.
import { reducedMotion } from "../../../services/motion";

const SLIDE_MS = 160;
let settleNow: (() => void) | null = null;
const sliding = new WeakMap<HTMLElement, () => void>();

// Opens or closes one pane beside the views; the flex gap goes with it, so the neighbour moves without a jump.
export function slideBox(box: HTMLElement, on: boolean): void {
  sliding.get(box)?.();
  if (box.hidden === !on) return;
  box.hidden = false;
  const size = box.offsetWidth;
  if (reducedMotion() || size === 0) {
    box.hidden = !on;
    return;
  }
  const gap = box.parentElement ? parseFloat(getComputedStyle(box.parentElement).columnGap) || 0 : 0;
  const shut = { width: "0px", marginRight: `${-gap}px`, opacity: 0 };
  const open = { width: `${size}px`, marginRight: "0px", opacity: 1 };
  box.style.overflow = "hidden";
  for (const child of box.children) if (child instanceof HTMLElement) child.style.minWidth = `${size}px`;
  box.inert = !on;
  const anim = box.animate(on ? [shut, open] : [open, shut], { duration: SLIDE_MS, easing: "ease-out" });
  let done = false;
  const finish = (): void => {
    if (done) return;
    done = true;
    sliding.delete(box);
    anim.cancel();
    box.hidden = !on;
    box.inert = false;
    box.style.overflow = "";
    for (const child of box.children) if (child instanceof HTMLElement) child.style.minWidth = "";
  };
  anim.addEventListener("finish", finish);
  sliding.set(box, finish);
}

export function slideSwap(out: HTMLElement, into: HTMLElement): void {
  settleNow?.();
  if (out.hidden && !into.hidden) return;
  const from = out.hidden ? 0 : out.offsetWidth;
  into.hidden = false;
  if (reducedMotion() || from === 0) {
    out.hidden = true;
    return;
  }
  const to = into.offsetWidth;
  const gap = out.parentElement ? parseFloat(getComputedStyle(out.parentElement).columnGap) || 0 : 0;
  // The flex gap between the two goes with the narrowing one, so the pair never changes width mid-swap.
  const [near, far] = out.compareDocumentPosition(into) & Node.DOCUMENT_POSITION_FOLLOWING ? ["marginRight", "marginLeft"] : ["marginLeft", "marginRight"];
  const wide = from > to ? out : into;
  for (const box of [out, into]) box.style.overflow = "hidden";
  for (const child of wide.children) if (child instanceof HTMLElement) child.style.minWidth = `${Math.max(from, to)}px`;
  out.inert = true;
  const options: KeyframeAnimationOptions = { duration: SLIDE_MS, easing: "ease-out" };
  const leave = out.animate([{ width: `${from}px`, [near]: "0px", opacity: 1 }, { width: "0px", [near]: `${-gap}px`, opacity: 0 }], options);
  into.animate([{ width: "0px", [far]: `${-gap}px`, opacity: 0 }, { width: `${to}px`, [far]: "0px", opacity: 1 }], options);
  let done = false;
  const finish = (): void => {
    if (done) return;
    done = true;
    settleNow = null;
    out.getAnimations().forEach((a) => a.cancel());
    into.getAnimations().forEach((a) => a.cancel());
    out.hidden = true;
    out.inert = false;
    for (const box of [out, into]) box.style.overflow = "";
    for (const child of wide.children) if (child instanceof HTMLElement) child.style.minWidth = "";
  };
  leave.addEventListener("finish", finish);
  settleNow = finish;
}
