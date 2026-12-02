// Native file images, fetched once per file and size, only for the items on screen and a few at a time; a repaint shows each one as it arrives.
import { convertFileSrc } from "@tauri-apps/api/core";
import { fileImage } from "./ipc/api";
import { keyOf, notify } from "./store/state";
import type { TreeNode } from "./ipc/types";

// Null marks a file with no native image, or one that could not be read; it keeps the generic icon.
const images = new Map<string, string | null>();
const settled = new Set<string>();

// A folder of pictures answers many requests at once; one repaint per burst keeps the views from redrawing for every picture.
const REPAINT_MS = 120;
let repaint: number | undefined;
const repaintSoon = (): void => {
  if (repaint !== undefined) return;
  repaint = window.setTimeout(() => {
    repaint = undefined;
    notify();
  }, REPAINT_MS);
};

// Windows draws no thumbnail for these without an extra codec, or a black one for SVG, while the webview draws them itself; an SVG shown as an image runs no script.
export const SELF_DRAWN = /\.(webp|avif|svg)$/i;
// Windows may have no thumbnail for these either, which the backend reports as none; the webview then draws the file.
const PICTURE = /\.(png|jpe?g|jfif|gif|bmp)$/i;

// An empty file has no picture to show: the webview is never pointed at it, and the backend answers with its type icon.
const hasContent = (n: TreeNode): boolean => n.stamps?.size !== 0;

const imageKey = (n: TreeNode, large: boolean): string => `${keyOf(n.relParts)}|${large ? "large" : "small"}`;

// Few at once, so a folder of thousands never floods the backend nor queues the folder listing behind it on the shared IPC.
const MAX_RUNNING = 4;
let running = 0;
const inFlight = new Set<string>();
// Items on screen whose image was not asked for yet, in the order they came into view.
const waiting = new Map<string, { n: TreeNode; large: boolean }>();
// The shown elements of each item; one scrolled away or dropped by a repaint or a new folder no longer needs its image.
const onScreen = new Map<string, Set<Element>>();
const watched = new Map<Element, { key: string; n: TreeNode; large: boolean }>();

const stillShown = (key: string): boolean => [...(onScreen.get(key) ?? [])].some((e) => e.isConnected);

function ask(key: string, n: TreeNode, large: boolean): void {
  running++;
  inFlight.add(key);
  void fileImage(n.relParts, large)
    .then(
      (src) => {
        const shown = src ?? (large && n.file && PICTURE.test(n.name) && hasContent(n) ? convertFileSrc(keyOf(n.relParts), "fmmedia") : null);
        images.set(key, shown);
        // Plain icons take their image in place, so a list that does not repaint, as the picker's, still gets it.
        for (const [target, slot] of watched) if (shown && slot.key === key && target instanceof HTMLImageElement) target.src = shown;
      },
      (e: unknown) => {
        images.set(key, null);
        console.warn(`No image for ${n.name}`, e);
      },
    )
    .finally(() => {
      settled.add(key);
      inFlight.delete(key);
      running--;
      // Even a file without a native image repaints, so its loader gives way to the icon.
      repaintSoon();
      pump();
    });
}

function pump(): void {
  for (const [key, job] of waiting) {
    if (running >= MAX_RUNNING) return;
    waiting.delete(key);
    if (stillShown(key)) ask(key, job.n, job.large);
  }
}

// The margin asks a little ahead of the scroll, so the next rows are usually drawn before they show.
const observer = new IntersectionObserver(
  (entries) => {
    for (const { target, isIntersecting } of entries) {
      const slot = watched.get(target);
      if (!slot) continue;
      const shown = onScreen.get(slot.key) ?? new Set<Element>();
      if (isIntersecting) {
        shown.add(target);
        onScreen.set(slot.key, shown);
        if (!settled.has(slot.key) && !inFlight.has(slot.key)) waiting.set(slot.key, { n: slot.n, large: slot.large });
      } else {
        shown.delete(target);
        if (!stillShown(slot.key)) waiting.delete(slot.key);
      }
    }
    // Every repaint replaces the elements, so the ones gone from the page are let go here.
    for (const [target, slot] of watched) {
      if (target.isConnected) continue;
      observer.unobserve(target);
      watched.delete(target);
      onScreen.get(slot.key)?.delete(target);
      if (!stillShown(slot.key)) {
        onScreen.delete(slot.key);
        waiting.delete(slot.key);
      }
    }
    pump();
  },
  { rootMargin: "200px" },
);

// The element stands for the item's image until it arrives; the image is asked for once the element comes into view.
export function watchImage(target: Element, n: TreeNode, large: boolean): void {
  const key = imageKey(n, large);
  if (settled.has(key)) return;
  watched.set(target, { key, n, large });
  observer.observe(target);
}

export function nativeImage(n: TreeNode, large: boolean): string | null {
  if (large && n.file && SELF_DRAWN.test(n.name) && hasContent(n)) return convertFileSrc(keyOf(n.relParts), "fmmedia");
  return images.get(imageKey(n, large)) ?? null;
}

// Not answered yet: the view shows the loader, not a generic icon that the real picture would replace a moment later.
export const imagePending = (n: TreeNode, large: boolean): boolean => !settled.has(imageKey(n, large));
