// Shared motion of the Properties window and the bar dropdowns: a left-to-right wipe cascade, a box that grows, and rows that glide to new places.
export const reducedMotion = (): boolean => window.matchMedia("(prefers-reduced-motion: reduce)").matches;

const GROW_MS = 180;
const GLIDE_MS = 150;
// Only the rows a user can see at once cascade; the rest of a long list appears together.
const CASCADE_ROWS = 12;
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
