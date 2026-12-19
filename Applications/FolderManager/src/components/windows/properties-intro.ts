// Entry motion of the Properties window: it opens as a bare title bar, grows to its full height, and its values wipe in one after another.
import { growPropertiesWindow } from "../../services/ipc/api";
import { reducedMotion, staggerReveal } from "../../services/motion";
import { textZoom } from "../../hooks/appearance";
import { reportError } from "../organisms/bars/status-line";

const nextFrame = (): Promise<number> => new Promise((done) => requestAnimationFrame(done));

let opened = false;

// The backend creates the window hidden at its title bar's height, centered for its final size; the CSS keeps the content at full height so the growth only uncovers it.
export async function openWindow(): Promise<void> {
  // Two frames so the labels are painted before the window is first seen.
  await nextFrame();
  await nextFrame();
  await growPropertiesWindow(!reducedMotion(), textZoom());
  opened = true;
}

// A new Text size zooms the page, so an open window takes the matching size; one still opening gets it from its growth.
export function fitToTextSize(): void {
  if (opened) growPropertiesWindow(false, textZoom()).catch((e: unknown) => reportError("warning", e, "Window size"));
}

// A reveal class that outlives its animation would replay it whenever the tab holding the item is shown again.
export const revealItems = (items: HTMLElement[], from: number): void => staggerReveal(items, from, "prop-reveal");

export const valuesOf = (root: ParentNode): HTMLElement[] => [...root.querySelectorAll<HTMLElement>(".prop-value")];

export const visibleValues = (rows: HTMLElement[]): HTMLElement[] => rows.filter((row) => !row.hidden).flatMap((row) => (row.lastElementChild instanceof HTMLElement ? [row.lastElementChild] : []));

export const playReveal = (main: HTMLElement): void => {
  main.classList.remove("prop-pending");
  main.classList.add("prop-play");
};
