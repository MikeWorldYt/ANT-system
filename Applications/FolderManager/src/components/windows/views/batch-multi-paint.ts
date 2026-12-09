// Draws one name of a rename of several tiles with its own caret and selection, as the browser only paints those in the focused field.
import { el } from "../../dom";
import { rangeOf } from "./batch-multi-text";

const part = (text: string, at: number, cls = ""): HTMLElement => el("span", { class: cls, "data-at": String(at) }, text);

export function paintLine(box: HTMLElement, line: { stem: string; anchor: number; head: number }, ext: string): void {
  const { stem, anchor, head } = line;
  const [a, b] = rangeOf(line);
  const caret = el("span", { class: "batch-caret", "aria-hidden": "true" });
  const picked = a === b ? [] : [part(stem.slice(a, b), a, "batch-multi-picked")];
  box.replaceChildren(part(stem.slice(0, a), 0), ...(head < anchor ? [caret, ...picked] : [...picked, caret]), part(stem.slice(b), b), part(ext, stem.length, "batch-multi-ext"));
}

// A press beside the text counts as its end.
export function offsetAt(box: HTMLElement, x: number, y: number, end: number): number {
  const hit = document.caretRangeFromPoint(x, y);
  const at = hit?.startContainer.parentElement?.dataset.at;
  return hit && at !== undefined && hit.startContainer instanceof Text && box.contains(hit.startContainer) ? Math.min(Number(at) + hit.startOffset, end) : end;
}
