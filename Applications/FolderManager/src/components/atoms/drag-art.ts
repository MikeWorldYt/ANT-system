// What a drag carries, drawn under the pointer: the item's own picture, or a stack of pages with the count for several.
import { convertFileSrc } from "@tauri-apps/api/core";
import { el } from "../dom";
import { folderIcon } from "./icons";
import { guiIcon } from "./gui-icons";
import { nativeImage, PICTURE, watchImage } from "../../services/file-images";
import { keyOf } from "../../services/store/state";
import type { TreeNode } from "../../services/ipc/types";

export function itemArt(n: TreeNode): HTMLElement {
  if (!n.file || /\.lnk$/i.test(n.name)) return folderIcon(n);
  // A copy, as the original waits for the small type icon, which would land on top of the picture.
  const img = folderIcon(n).cloneNode() as HTMLImageElement;
  const known = nativeImage(n, true);
  // A GIF plays only from its file, and a list view has no large picture loaded yet.
  const src = /\.gif$/i.test(n.name) || (!known && PICTURE.test(n.name)) ? convertFileSrc(keyOf(n.relParts), "fmmedia") : known;
  if (known?.startsWith("data:")) img.src = known;
  if (!src) watchImage(img, n, true);
  else if (src !== img.src) {
    // The icon stays until the picture is decoded, then gives way to it mid-drag.
    const full = new Image();
    const show = (): void => void (img.src = full.src);
    full.src = src;
    if (full.complete && full.naturalWidth > 0) show();
    else full.addEventListener("load", show, { once: true });
  }
  return img;
}

export const dragArt = (art: HTMLElement, count = 1): HTMLElement =>
  count > 1 ? el("span", { class: "drag-ghost-art" }, guiIcon("files"), el("span", { class: "drag-ghost-count" }, String(count))) : el("span", { class: "drag-ghost-art" }, art);
