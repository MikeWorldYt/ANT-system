// Entry motion of the Properties window: it opens as a bare title bar, grows to its full height, and its values wipe in one after another.
import { growPropertiesWindow } from "../../services/ipc/api";

const nextFrame = (): Promise<number> => new Promise((done) => requestAnimationFrame(done));

// The backend creates the window hidden at a 1px content height, centered for its final size; the CSS keeps the content at full height so the growth only uncovers it.
export async function openWindow(): Promise<void> {
  // Two frames so the labels are painted before the window is first seen.
  await nextFrame();
  await nextFrame();
  await growPropertiesWindow(!window.matchMedia("(prefers-reduced-motion: reduce)").matches);
}

// A reveal class that outlives its animation would replay it whenever the tab holding the item is shown again.
export function revealItems(items: HTMLElement[], from: number): void {
  items.forEach((item, i) => {
    item.style.setProperty("--i", String(from + i));
    item.classList.add("prop-reveal");
    for (const end of ["animationend", "animationcancel"]) item.addEventListener(end, () => item.classList.remove("prop-reveal"), { once: true });
  });
}

export const valuesOf = (root: ParentNode): HTMLElement[] => [...root.querySelectorAll<HTMLElement>(".prop-value")];

export const visibleValues = (rows: HTMLElement[]): HTMLElement[] => rows.filter((row) => !row.hidden).flatMap((row) => (row.lastElementChild instanceof HTMLElement ? [row.lastElementChild] : []));

export const playReveal = (main: HTMLElement): void => {
  main.classList.remove("prop-pending");
  main.classList.add("prop-play");
};
