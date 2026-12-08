// Esc leaves Batch mode, but only when nothing else on screen is waiting for that same key.
import { batch, closeBatch } from "./batch";
import { returningFromMenu } from "../../components/organisms/menus/menu-popup-host";

// Dialogs, menus and popups, the tour, the replay, the rename of several tiles, and the ghost or band of a running drag.
const BUSY = 'dialog[open], .ctx-menu, [role="menu"], .view-segment, .tour-tip, .tour-checklist, .batch-replay:not([hidden]), .batch-multi-sink, .batch-ghost, .drag-ghost, .marquee';

const isField = (t: EventTarget | null): boolean => t instanceof HTMLElement && (t.isContentEditable || t.matches("textarea, select, input:not([type='checkbox'], [type='radio'])"));

// Captured so menus and popups are still in the page when the key arrives; the drag and replay handlers have already consumed theirs.
export function installBatchEscape(): void {
  window.addEventListener(
    "keydown",
    (ev) => {
      if (ev.key !== "Escape" || ev.defaultPrevented || !batch || isField(ev.target)) return;
      if (document.body.classList.contains("touring") || returningFromMenu() || document.querySelector(BUSY)) return;
      closeBatch();
    },
    true,
  );
}
