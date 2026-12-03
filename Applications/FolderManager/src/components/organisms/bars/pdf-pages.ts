// A PDF in the side panel: one page at a time, turned with the buttons below it or the arrow keys.
import { el } from "../../dom";
import { pdfPage } from "../../../services/ipc/api";
import { reportError } from "./status-line";
import type { TreeNode } from "../../../services/ipc/types";

// Drawn pages kept for the session, so a PDF shown again does not wait on the renderer; a new modified time misses it.
const drawnPages = new Map<string, { url: string; count: number }>();
const DRAWN_CAP = 60;

export function pdfPages(n: TreeNode, still: () => boolean): HTMLElement {
  const img = el("img", { alt: `${n.name}, page 1`, draggable: "false", hidden: "" });
  const loading = el("div", { class: "preview-loading", role: "status", "aria-label": `Loading ${n.name}` });
  const prev = el("button", { type: "button", class: "pdf-turn", "aria-label": "Previous page", title: "Previous page", disabled: "" }, "‹");
  const next = el("button", { type: "button", class: "pdf-turn", "aria-label": "Next page", title: "Next page", disabled: "" }, "›");
  const count = el("span", { class: "pdf-count", "aria-live": "polite" }, "…");
  const bar = el("div", { class: "pdf-bar", hidden: "" }, prev, count, next);
  const box = el("div", { class: "pdf-pages", tabindex: "0", "aria-label": `Pages of ${n.name}` }, loading, img, bar);
  let page = 0;
  let pages = 1;

  const keyOf = (at: number) => `${n.relParts.join("/")}|${n.stamps.modified ?? ""}|${at}`;
  function paint(at: number, drawn: { url: string; count: number }): void {
    page = Math.min(at, drawn.count - 1);
    pages = drawn.count;
    img.src = drawn.url;
    img.hidden = false;
    loading.hidden = true;
    img.alt = `${n.name}, page ${page + 1} of ${pages}`;
    count.textContent = `${page + 1} / ${pages}`;
    bar.hidden = pages < 2;
    prev.disabled = page === 0;
    next.disabled = page >= pages - 1;
  }

  function show(at: number): void {
    const cached = drawnPages.get(keyOf(at));
    if (cached) return paint(at, cached);
    pdfPage(n.relParts, at)
      .then((drawn) => {
        if (!drawn) {
          loading.hidden = true;
          return;
        }
        if (drawnPages.size >= DRAWN_CAP) drawnPages.delete(drawnPages.keys().next().value ?? "");
        drawnPages.set(keyOf(at), { url: drawn.url, count: drawn.count });
        if (still()) paint(at, drawn);
      })
      .catch((e: unknown) => {
        loading.hidden = true;
        reportError("warning", e, "PDF preview");
      });
  }

  const turn = (by: number): void => {
    const to = page + by;
    if (to >= 0 && to < pages) show(to);
  };
  prev.addEventListener("click", () => turn(-1));
  next.addEventListener("click", () => turn(1));
  box.addEventListener("keydown", (ev) => {
    if (ev.key !== "ArrowLeft" && ev.key !== "ArrowRight") return;
    ev.preventDefault();
    ev.stopPropagation();
    turn(ev.key === "ArrowLeft" ? -1 : 1);
  });
  show(0);
  return box;
}
