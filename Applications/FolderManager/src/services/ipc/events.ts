// Tauri event subscriptions kept out of api.ts, which owns only command calls.
import { emit, listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { getCurrentWindow } from "@tauri-apps/api/window";
import type { DragDropEvent } from "@tauri-apps/api/webview";
import type { ItemTotals, ReviewIndexEvent, StorageChangedEvent, TransferProgress, UiRequest } from "./types";

export const onReviewIndex = (fn: (e: ReviewIndexEvent) => void) =>
  listen<ReviewIndexEvent>("fm://review-index", (ev) => fn(ev.payload));

export const onWindowFocus = (fn: () => void) =>
  getCurrentWindow().onFocusChanged(({ payload }) => { if (payload) fn(); });

export const onFileDrag = (fn: (e: DragDropEvent) => void) => getCurrentWebview().onDragDropEvent(({ payload }) => fn(payload));

export const onStorageChanged =(fn: (e: StorageChangedEvent) => void) =>
  listen<StorageChangedEvent>("storage-changed", (ev) => fn(ev.payload));

// The payload is the root marker of the native folder that changed.
export const onDownloadsChanged = (fn: (root: string) => void) => listen<string>("fm://downloads-changed", (ev) => fn(ev.payload));

export const onFolderSize = (fn: (relParts: string[], size: number) => void) =>
  listen<{ relParts: string[]; size: number }>("fm://folder-size", (ev) => fn(ev.payload.relParts, ev.payload.size));

export const onItemTotals = (fn: (t: ItemTotals) => void) => listen<ItemTotals>("fm://properties-totals", (ev) => fn(ev.payload));

export const onDownloadsDictionary = (fn: () => void) => listen("fm://downloads-dictionary", () => fn());

export const onUiRequest = (fn: (e: UiRequest) => void) => listen<UiRequest>("fm://ui-request", (ev) => fn(ev.payload));

export const onWindowTitle = (fn: (title: string) => void) => listen<string>("fm://window-title", (ev) => fn(ev.payload));

// The main window's look, sent to the Properties windows so they follow it while open.
const APPEARANCE = "fm://appearance";
export const shareAppearance = <T>(look: T) => emit(APPEARANCE, look);
export const onAppearance = <T>(fn: (look: T) => void) => listen<T>(APPEARANCE, (ev) => fn(ev.payload));

// The watcher skips the .ant folders and this process's own change log entries, so a worknode's info saved in one window is announced to the others.
const NODE_SAVED = "fm://node-saved";
export const shareNodeSaved = (relParts: string[]) => emit(NODE_SAVED, { relParts, from: getCurrentWindow().label });
export const onNodeSaved = (fn: (relParts: string[]) => void) =>
  listen<{ relParts: string[]; from: string }>(NODE_SAVED, (ev) => {
    if (ev.payload.from !== getCurrentWindow().label) fn(ev.payload.relParts);
  });

export const onTransfer =(fn: (p: TransferProgress) => void) => listen<TransferProgress>("fm://transfer", (ev) => fn(ev.payload));
