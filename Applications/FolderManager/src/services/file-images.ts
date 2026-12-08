// Native file images, fetched once per file and size, only for the items on screen and a few at a time; a repaint shows each one as it arrives.
import { convertFileSrc } from "@tauri-apps/api/core";
import { fileImage } from "./ipc/api";
import { keyOf, notify } from "./store/state";
import type { TreeNode } from "./ipc/types";

// Null marks a file with no native image, or one that could not be read; it keeps the generic icon. A key held here is settled.
const images = new Map<string, string | null>();
// Least recently used first, so a long session of big folders drops the images scrolled past long ago, not the ones on screen.
const MAX_IMAGES = 1000;
const remember = (key: string, src: string | null): void => {
  images.delete(key);
  images.set(key, src);
  if (images.size > MAX_IMAGES) images.delete(images.keys().next().value as string);
};
const recall = (key: string): string | null | undefined => {
  const src = images.get(key);
  if (src !== undefined) remember(key, src);
  return src;
};
const settled = (key: string): boolean => images.has(key);

// A small icon depends on the file type alone, except for these, which carry an icon of their own per file.
const OWN_ICON = /\.(exe|lnk|ico|url|msi|cur|ani|appref-ms)$/i;
const MAX_TYPES = 500;
const typeIcons = new Map<string, string>();
const typeOf = (n: TreeNode, large: boolean): string | undefined => {
  if (large || !n.file || OWN_ICON.test(n.name)) return undefined;
  const dot = n.name.lastIndexOf(".");
  return dot < 0 || dot === n.name.length - 1 ? undefined : n.name.slice(dot + 1).toLowerCase();
};
const typeIcon = (n: TreeNode, large: boolean): string | undefined => {
  const type = typeOf(n, large);
  return type === undefined ? undefined : typeIcons.get(type);
};
const learnType = (n: TreeNode, large: boolean, src: string | null): void => {
  const type = typeOf(n, large);
  if (type === undefined || src === null) return;
  if (typeIcons.size >= MAX_TYPES && !typeIcons.has(type)) typeIcons.clear();
  typeIcons.set(type, src);
};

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
export const PICTURE = /\.(png|jpe?g|jfif|gif|bmp)$/i;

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
const watchedByKey = new Map<string, Set<Element>>();

const stillShown = (key: string): boolean => [...(onScreen.get(key) ?? [])].some((e) => e.isConnected);

// Plain icons take their image in place, so a list that does not repaint, as the picker's, still gets it.
function showInPlace(key: string, src: string | null): void {
  if (!src) return;
  for (const target of watchedByKey.get(key) ?? []) if (target instanceof HTMLImageElement) target.src = src;
}

function ask(key: string, n: TreeNode, large: boolean): void {
  running++;
  inFlight.add(key);
  void fileImage(n.relParts, large)
    .then(
      (src) => {
        const shown = src ?? (large && n.file && PICTURE.test(n.name) && hasContent(n) ? convertFileSrc(keyOf(n.relParts), "fmmedia") : null);
        remember(key, shown);
        learnType(n, large, shown);
        showInPlace(key, shown);
      },
      (e: unknown) => {
        remember(key, null);
        console.warn(`No image for ${n.name}`, e);
      },
    )
    .finally(() => {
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
    if (!stillShown(key)) continue;
    const known = typeIcon(job.n, job.large);
    if (known === undefined) {
      ask(key, job.n, job.large);
      continue;
    }
    showInPlace(key, known);
    repaintSoon();
  }
}

function unwatch(target: Element, slot: { key: string }): void {
  observer.unobserve(target);
  watched.delete(target);
  const same = watchedByKey.get(slot.key);
  same?.delete(target);
  if (same?.size === 0) watchedByKey.delete(slot.key);
  onScreen.get(slot.key)?.delete(target);
  if (!stillShown(slot.key)) {
    onScreen.delete(slot.key);
    waiting.delete(slot.key);
  }
}

// Every repaint replaces the elements; the ones gone from the page are let go once the watched set has doubled, so the sweep stays cheap per element.
const MIN_SWEEP = 256;
let sweepAt = MIN_SWEEP;
function sweepGone(): void {
  if (watched.size < sweepAt) return;
  for (const [target, slot] of watched) if (!target.isConnected) unwatch(target, slot);
  sweepAt = Math.max(MIN_SWEEP, watched.size * 2);
}

// The margin asks a little ahead of the scroll, so the next rows are usually drawn before they show.
const observer = new IntersectionObserver(
  (entries) => {
    for (const { target, isIntersecting } of entries) {
      const slot = watched.get(target);
      if (!slot) continue;
      if (!target.isConnected) {
        unwatch(target, slot);
        continue;
      }
      const shown = onScreen.get(slot.key) ?? new Set<Element>();
      if (isIntersecting) {
        shown.add(target);
        onScreen.set(slot.key, shown);
        if (!settled(slot.key) && !inFlight.has(slot.key)) waiting.set(slot.key, { n: slot.n, large: slot.large });
      } else {
        shown.delete(target);
        if (!stillShown(slot.key)) waiting.delete(slot.key);
      }
    }
    sweepGone();
    pump();
  },
  { rootMargin: "200px" },
);

// The element stands for the item's image until it arrives; the image is asked for once the element comes into view.
export function watchImage(target: Element, n: TreeNode, large: boolean): void {
  const key = imageKey(n, large);
  if (settled(key) || typeIcon(n, large) !== undefined) return;
  const before = watched.get(target);
  if (before && before.key !== key) unwatch(target, before);
  watched.set(target, { key, n, large });
  const same = watchedByKey.get(key) ?? new Set<Element>();
  same.add(target);
  watchedByKey.set(key, same);
  observer.observe(target);
}

export function nativeImage(n: TreeNode, large: boolean): string | null {
  if (large && n.file && SELF_DRAWN.test(n.name) && hasContent(n)) return convertFileSrc(keyOf(n.relParts), "fmmedia");
  const known = recall(imageKey(n, large));
  return known !== undefined ? known : (typeIcon(n, large) ?? null);
}

// Not answered yet: the view shows the loader, not a generic icon that the real picture would replace a moment later.
export const imagePending = (n: TreeNode, large: boolean): boolean => !settled(imageKey(n, large)) && typeIcon(n, large) === undefined;
