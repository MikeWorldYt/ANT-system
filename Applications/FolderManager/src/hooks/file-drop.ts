// Files dragged in from Explorer: highlight the folder under the pointer and hand the drop to the backend.
import * as api from "../services/ipc/api";
import { dropFiles, placeInNative } from "./ops";
import { announceDrop, DROP_TARGET, folderMoveActive, moveDragged, targetAt } from "./folder-move";
import { reportError, setStatus } from "../components/organisms/bars/status-line";
import { findNode, state } from "../services/store/state";
import type { DragDropEvent } from "@tauri-apps/api/webview";
import { inSystem } from "../services/ipc/types";
import { batch } from "./automations/batch";
import { dropIntoBatch, groupAt } from "./automations/batch-drop";

const HIGHLIGHT = "drop-target";
let marked: HTMLElement | null = null;

const dialogOpen = () => document.querySelector("dialog[open]") !== null;

// Tauri reports physical pixels relative to the webview, while elementFromPoint takes CSS pixels.
function nodeElementAt({ x, y }: { x: number; y: number }): HTMLElement | null {
  const ratio = window.devicePixelRatio;
  return document.elementFromPoint(x / ratio, y / ratio)?.closest<HTMLElement>(DROP_TARGET) ?? null;
}

function mark(next: HTMLElement | null): void {
  if (next === marked) return;
  marked?.classList.remove(HIGHLIGHT);
  next?.classList.add(HIGHLIGHT);
  marked = next;
}

export function handleFileDrag(e: DragDropEvent): void {
  if (folderMoveActive()) return;
  if (e.type === "leave") return mark(null);
  // While a batch is open its view takes the drop: the files land in its folder, and a group under the pointer may claim them.
  if (batch && !dialogOpen()) {
    const ratio = window.devicePixelRatio;
    const under = document.elementFromPoint(e.position.x / ratio, e.position.y / ratio);
    if (under?.closest(".batch")) {
      const group = groupAt(under);
      if (e.type !== "drop") return mark(group ?? under.closest<HTMLElement>(".batch-scroll"));
      mark(null);
      void dropIntoBatch(e.paths, group);
      return;
    }
  }
  const native = targetAt({ x: e.position.x / window.devicePixelRatio, y: e.position.y / window.devicePixelRatio });
  if (native && inSystem(native.parts)) {
    if (e.type !== "drop") return mark(native.el);
    mark(null);
    void dropOnNative(native.parts, e.paths);
    return;
  }
  const hit = dialogOpen() ? null : nodeElementAt(e.position);
  // Reserved, missing and locked folders take no files, except review folders; a refused drop still reaches the backend for its message.
  if (e.type !== "drop") return mark(hit && !hit.matches(".reserved, .ghost, .locked:not(.rev)") && hit.dataset.key !== "" ? hit : null);
  mark(null);
  if (dialogOpen()) return;
  // A graph box carries its folder's key with "#files" after it; the files land in that folder.
  const key = hit?.dataset.key?.replace(/#files$/, "");
  if (key === undefined) return setStatus("warning", "Drop onto a folder");
  // The storage root has the empty key; "".split("/") would be [""], so it maps to an empty target for the backend to refuse.
  const target = key === "" ? [] : key.split("/");
  void dropFrom(target, e.paths);
}

// What already sits in the folder was dragged out and back, so dropping it there changes nothing.
async function dropOnNative(target: string[], paths: string[]): Promise<void> {
  const here = new Set((target.length === 1 ? (state.system[target[0] ?? ""] ?? []) : (findNode(target)?.children ?? [])).map((n) => n.absPath.toLowerCase()));
  const coming = paths.filter((p) => !here.has(p.toLowerCase()));
  if (coming.length > 0) await placeInNative(target, [], coming, true);
}

// Explorer can hand back folders the storage already holds; moved, they go through the in-app move so their record follows them.
async function dropFrom(target: string[], paths: string[]): Promise<void> {
  const inside = await storageFolders(paths);
  const rest = paths.filter((p) => !inside.has(p));
  if (inside.size > 0) await moveDragged([...inside.values()], target, false);
  if (rest.length > 0) await dropFiles(target, rest).then(() => announceDrop(target, rest.length, null));
}

// A Ctrl drop stays a copy, which drop_files already makes, so only a plain drop is taken over.
async function storageFolders(paths: string[]): Promise<Map<string, string[]>> {
  const found = new Map<string, string[]>();
  const root = (state.tree?.root ?? "").replace(/\//g, "\\").replace(/\\+$/, "");
  if (!root) return found;
  const prefix = `${root.toLowerCase()}\\`;
  for (const p of paths) {
    const path = p.replace(/\//g, "\\");
    if (!path.toLowerCase().startsWith(prefix)) continue;
    const parts = path.slice(prefix.length).split("\\").filter(Boolean);
    const node = findNode(parts);
    if (node && !node.file) found.set(p, parts);
  }
  if (found.size === 0) return found;
  try {
    if (await api.dropCopies()) found.clear();
  } catch (e) {
    reportError("warning", e, "Drop");
    found.clear();
  }
  return found;
}
