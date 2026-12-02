// Shared motion of the Properties window and the bar dropdowns: a left-to-right wipe cascade, a box that grows, and rows that glide to new places.
import { readPref, savePref } from "./store/prefs";

const MOTION_PREF = "fm.animations";
// Kept in memory too, so the choice holds for this session when storage is blocked.
let animations = readPref(MOTION_PREF) !== "off";
// The class turns off the CSS transitions and animations, which the scripted ones below cannot reach.
document.documentElement.classList.toggle("no-motion", !animations);

export const animationsOn = (): boolean => animations;

export function setAnimationsOn(on: boolean): void {
  animations = on;
  savePref(MOTION_PREF, on ? "on" : "off");
  document.documentElement.classList.toggle("no-motion", !on);
}

export const reducedMotion = (): boolean => !animations || window.matchMedia("(prefers-reduced-motion: reduce)").matches;

export const GROW_MS = 180;
const GLIDE_MS = 150;
// Only the rows a user can see at once cascade; the rest of a long list appears together.
export const CASCADE_ROWS = 12;
// The wipe's length and the delay between rows, as reveal.css sets them.
export const WIPE_MS = 150;
export const STEP_MS = 25;
const WIPE = "reveal-wipe";

interface Frame {
  height: string;
  paddingTop: string;
  paddingBottom: string;
}

interface Spot {
  top: number;
  step: string;
  played: number | null;
}

export interface Snap {
  from: Frame;
  spots: Map<string, Spot>;
}

const SLIVER: Frame = { height: "1px", paddingTop: "0px", paddingBottom: "0px" };

const frameOf = (box: HTMLElement): Frame => {
  const { height, paddingTop, paddingBottom } = getComputedStyle(box);
  return { height, paddingTop, paddingBottom };
};

// A reveal class that outlives its animation would replay it whenever the item is shown again.
function play(item: HTMLElement, cls: string): void {
  item.classList.add(cls);
  for (const end of ["animationend", "animationcancel"]) item.addEventListener(end, () => item.classList.remove(cls), { once: true });
}

export function staggerReveal(items: HTMLElement[], from: number, cls: string): void {
  items.forEach((item, i) => {
    item.style.setProperty("--i", String(from + i));
    play(item, cls);
  });
}

// Grows the box from `from` (a sliver by default) to the height it has now, keeping any scroll clamp it already has.
export function growBox(box: HTMLElement, from: Frame = SLIVER): void {
  if (reducedMotion()) return;
  // A growth still running would skew the height measured below.
  box.getAnimations().forEach((a) => a.cancel());
  const to = frameOf(box);
  if (from.height === to.height && from.paddingTop === to.paddingTop && from.paddingBottom === to.paddingBottom) return;
  // A scrollbar would flash while the box is shorter than its content.
  box.style.overflowY = "hidden";
  const anim = box.animate([{ ...from }, { ...to }], { duration: GROW_MS, easing: "ease-out" });
  const done = (): void => {
    if (box.getAnimations().every((a) => a === anim || a.playState === "finished")) box.style.overflowY = "";
  };
  anim.addEventListener("finish", done);
  anim.addEventListener("cancel", done);
}

// Leaving is quicker than arriving.
const SHRINK_MS = 100;
const GONE: Frame = { height: "0px", paddingTop: "0px", paddingBottom: "0px" };
const leaving = new WeakMap<HTMLElement, Animation>();

// Shrinks the box to nothing and then calls `done`, which must hide or remove it; a box that takes no room skips the animation.
export function shrinkBox(box: HTMLElement, done: () => void): Animation | null {
  if (reducedMotion() || box.offsetHeight === 0) {
    done();
    return null;
  }
  box.getAnimations().forEach((a) => a.cancel());
  const from = frameOf(box);
  box.style.overflowY = "hidden";
  // Held at zero until `done` runs, so the box never flashes back to full height.
  const anim = box.animate([{ ...from }, { ...GONE }], { duration: SHRINK_MS, easing: "ease-out", fill: "forwards" });
  anim.addEventListener("finish", () => {
    box.style.overflowY = "";
    done();
  });
  anim.addEventListener("cancel", () => {
    box.style.overflowY = "";
  });
  return anim;
}

// Shows or hides a section with a height transition; asking for the state it already has changes nothing.
export function toggleBox(box: HTMLElement, show: boolean): void {
  const pending = leaving.get(box);
  if (show !== (box.hidden || pending !== undefined)) return;
  if (show) {
    pending?.cancel();
    leaving.delete(box);
    const wasHidden = box.hidden;
    box.hidden = false;
    if (wasHidden) growBox(box);
    return;
  }
  const anim = shrinkBox(box, () => {
    leaving.delete(box);
    box.hidden = true;
  });
  if (anim) leaving.set(box, anim);
}

export function fadeIn(item: HTMLElement): void {
  if (!reducedMotion()) item.animate({ opacity: [0, 1] }, { duration: GROW_MS, easing: "ease-out" });
}

export function revealRows(rows: HTMLElement[]): void {
  if (!reducedMotion()) staggerReveal(rows.slice(0, CASCADE_ROWS), 0, "dd-reveal");
}

const wipeOf = (row: HTMLElement): Animation | undefined => row.getAnimations().find((a) => a instanceof CSSAnimation && a.animationName === WIPE);

// Call before a live box is rebuilt: notes where its keyed rows are and stops running growth so the next height can be measured.
export function capture(box: HTMLElement): Snap {
  const from = frameOf(box);
  const spots = new Map<string, Spot>();
  for (const row of box.querySelectorAll<HTMLElement>("[data-rk]")) {
    const run = wipeOf(row);
    spots.set(row.dataset.rk ?? "", { top: row.getBoundingClientRect().top, step: row.style.getPropertyValue("--i"), played: run ? Number(run.currentTime) + (parseFloat(row.style.getPropertyValue("--played")) || 0) : null });
  }
  box.getAnimations().forEach((a) => a.cancel());
  return { from, spots };
}

// Call after the rebuild: rows that are new wipe in, kept rows glide from where they were, and the box grows or shrinks to its new height.
// A null snap means the box has just opened.
export function settle(box: HTMLElement, snap: Snap | null): void {
  if (reducedMotion()) return;
  const fresh: HTMLElement[] = [];
  for (const row of box.querySelectorAll<HTMLElement>("[data-rk]")) {
    const was = snap?.spots.get(row.dataset.rk ?? "");
    if (!was) {
      fresh.push(row);
      continue;
    }
    const dy = was.top - row.getBoundingClientRect().top;
    if (Math.abs(dy) > 0.5) row.animate({ transform: [`translateY(${dy}px)`, "none"] }, { duration: GLIDE_MS, easing: "ease-out" });
    // A rebuild must not cut a wipe short: the new row picks it up where the old one was.
    if (was.played !== null) {
      row.style.setProperty("--i", was.step);
      row.style.setProperty("--played", `${was.played}ms`);
      play(row, "dd-reveal");
    }
  }
  revealRows(fresh);
  growBox(box, snap?.from);
}

const ENTER_MS = 200;
const ENTER_STEP_MS = 28;
const ENTER_SHIFT = "40px";
// Past the first screenful the stagger stops growing, so a long list does not wait to appear.
const ENTER_STAGGER_ITEMS = 20;
const ENTER_TOTAL_MS = ENTER_STAGGER_ITEMS * ENTER_STEP_MS + ENTER_MS;

// Null while the startup splash still covers the window, so the entry starts when it lifts.
let entryStart: number | null = null;
let waiting: Animation[] = [];
// The latest start offset given to this entry, so it counts as running until its last group lands.
let entryOffset = 0;

// Marks the moment the root entry begins; under the splash it begins when the splash lifts.
export function beginEntry(): void {
  entryOffset = 0;
  const splash = document.getElementById("splash");
  if (!splash || splash.classList.contains("leaving")) {
    entryStart = performance.now();
    return;
  }
  entryStart = null;
  const lift = new MutationObserver(() => {
    if (splash.isConnected && !splash.classList.contains("leaving")) return;
    lift.disconnect();
    entryStart = performance.now();
    waiting.forEach((a) => a.play());
    waiting = [];
  });
  lift.observe(splash, { attributes: true });
  lift.observe(document.body, { childList: true });
}

// Slides the items in from the right, one after another; a repaint during the entry resumes it where it was.
export function enterFromRight(items: HTMLElement[], offset = 0): void {
  if (reducedMotion()) return;
  entryOffset = Math.max(entryOffset, offset);
  const elapsed = entryStart === null ? 0 : performance.now() - entryStart;
  if (elapsed >= ENTER_TOTAL_MS + offset) return;
  items.forEach((item, i) => {
    const anim = item.animate({ opacity: [0, 1], transform: [`translateX(${ENTER_SHIFT})`, "none"] }, { duration: ENTER_MS, delay: offset + Math.min(i, ENTER_STAGGER_ITEMS) * ENTER_STEP_MS, easing: "ease-out", fill: "backwards" });
    anim.currentTime = elapsed;
    if (entryStart === null) {
      anim.pause();
      waiting.push(anim);
    }
  });
}

export const entering = (): boolean => entryStart === null || performance.now() - entryStart < ENTER_TOTAL_MS + entryOffset;

const POP_MS = 140;

// A menu grows out of the point it was opened from, wherever placement moved it.
export function popIn(menu: HTMLElement, x: number, y: number): void {
  if (reducedMotion()) return;
  const r = menu.getBoundingClientRect();
  menu.style.transformOrigin = `${x - r.left}px ${y - r.top}px`;
  menu.animate({ opacity: [0, 1], transform: ["scale(0.85)", "none"] }, { duration: POP_MS, easing: "ease-out" });
  // Its rows then fade in one after another, top to bottom.
  menu.querySelectorAll<HTMLElement>(".ctx-item, .view-segment > button").forEach((item, i) => item.animate({ opacity: [0, 1], transform: ["translateY(-3px)", "none"] }, { duration: 160, delay: 40 + Math.min(i, 14) * 18, easing: "ease-out", fill: "backwards" }));
}

// Shrinks back toward the same point, then leaves the page.
export function popOut(menu: HTMLElement): void {
  if (reducedMotion()) return menu.remove();
  menu.style.pointerEvents = "none";
  menu.animate({ opacity: [1, 0], transform: ["none", "scale(0.85)"] }, { duration: POP_MS * 0.7, easing: "ease-in", fill: "forwards" }).finished.then(() => menu.remove(), () => menu.remove());
}

// A new tab widens from nothing, left to right, and only then shows its title.
export function growTab(tab: HTMLElement): void {
  if (reducedMotion()) return;
  const width = tab.offsetWidth;
  tab.animate({ width: ["0px", `${width}px`], minWidth: ["0px", "0px"], opacity: [0, 1] }, { duration: 180, easing: "ease-out" });
  tab.style.overflow = "hidden";
  const content = [...tab.children].map((c) => c.animate({ opacity: [0, 1] }, { duration: 140, delay: 160, easing: "ease-out", fill: "backwards" }));
  void Promise.allSettled(content.map((a) => a.finished)).then(() => tab.style.removeProperty("overflow"));
}

// The reverse of growTab: the title fades out first, then the tab narrows away.
export async function shrinkTab(tab: HTMLElement): Promise<void> {
  if (reducedMotion() || tab.dataset.closing) return;
  tab.dataset.closing = "true";
  tab.style.pointerEvents = "none";
  await Promise.allSettled([...tab.children].map((c) => c.animate({ opacity: [1, 0] }, { duration: 120, easing: "ease-in", fill: "forwards" }).finished));
  tab.style.overflow = "hidden";
  await tab.animate({ width: [`${tab.offsetWidth}px`, "0px"], minWidth: ["0px", "0px"], opacity: [1, 0] }, { duration: 160, easing: "ease-in", fill: "forwards" }).finished.catch(() => undefined);
}

// A tab that splits grows from its single width; the parts after its first half fade in as it does.
export function widenTab(tab: HTMLElement, from: number): void {
  if (reducedMotion()) return;
  tab.style.overflow = "hidden";
  const grow = tab.animate({ width: [`${from}px`, `${tab.offsetWidth}px`], minWidth: ["0px", "0px"] }, { duration: 200, easing: "ease-out" });
  const added = [...tab.children].slice(2).map((c) => c.animate({ opacity: [0, 1] }, { duration: 160, delay: 120, easing: "ease-out", fill: "backwards" }));
  void Promise.allSettled([grow.finished, ...added.map((a) => a.finished)]).then(() => tab.style.removeProperty("overflow"));
}

// Rows fade in one after another, top to bottom.
export function cascadeIn(items: HTMLElement[]): void {
  if (reducedMotion()) return;
  items.forEach((item, i) => item.animate({ opacity: [0, 1], transform: ["translateY(-4px)", "none"] }, { duration: 180, delay: Math.min(i, 14) * 30, easing: "ease-out", fill: "backwards" }));
}
