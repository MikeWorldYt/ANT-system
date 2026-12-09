// Cuts the workspaces out of the window frame fill, so frame and panels share one opacity while the workspaces keep their own.
const HOLES = ".tree-host, .batch, .board, .adv-search.start";

let frame = 0;
let active = false;
const resize = new ResizeObserver(() => schedule());
const mutate = new MutationObserver(() => schedule());

function schedule(): void {
  if (active && !frame) frame = requestAnimationFrame(paint);
}

function paint(): void {
  frame = 0;
  const w = innerWidth, h = innerHeight;
  const radius = parseFloat(getComputedStyle(document.documentElement).getPropertyValue("--radius-md")) || 0;
  const holes = [...document.querySelectorAll<HTMLElement>(HOLES)].map((el) => el.getBoundingClientRect()).filter((r) => r.width > 0 && r.height > 0);
  const zoom = parseFloat(document.documentElement.style.zoom) || 1;
  const rects = holes.map((r) => `<rect x="${r.left}" y="${r.top}" width="${r.width}" height="${r.height}" rx="${radius * zoom}"/>`).join("");
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${w} ${h}" preserveAspectRatio="none"><rect width="${w}" height="${h}" fill="white"/><g fill="black">${rects}</g></svg>`;
  document.documentElement.style.setProperty("--frame-mask", `url("data:image/svg+xml,${encodeURIComponent(svg)}")`);
  for (const el of document.querySelectorAll<HTMLElement>(HOLES)) resize.observe(el);
}

export function syncFrameMask(on: boolean): void {
  if (on === active) return;
  active = on;
  if (!on) {
    resize.disconnect();
    mutate.disconnect();
    removeEventListener("resize", schedule);
    document.documentElement.style.removeProperty("--frame-mask");
    return;
  }
  addEventListener("resize", schedule);
  mutate.observe(document.body, { subtree: true, childList: true, attributes: true, attributeFilter: ["class", "hidden"] });
  schedule();
}
