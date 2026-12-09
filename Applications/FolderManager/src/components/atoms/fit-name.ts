// A clamped file name is cut in the middle, so its extension stays in sight however long the name is.
import { extOf } from "../molecules/keep-extension";

const ELLIPSIS = "…";
const CACHE_LIMIT = 4000;

interface Job { texts: HTMLElement[]; key: string; stem: string; ext: string; low: number; high: number; mid: number }

const cache = new Map<string, string>();

const overflows = (text: HTMLElement): boolean => text.scrollHeight > text.clientHeight + 1;
const candidate = (job: Job, keep: number): string => `${job.stem.slice(0, keep).trimEnd()}${ELLIPSIS}${job.ext}`;
const show = (text: HTMLElement, value: string): void => { if (text.textContent !== value) text.textContent = value; };

// Width is read after the full name is shown: a shrink-to-fit box only reports its real room then.
function cacheKey(text: HTMLElement, full: string): string {
  const cs = getComputedStyle(text);
  return `${cs.fontStyle} ${cs.fontWeight} ${cs.fontSize} ${cs.fontFamily}|${cs.lineHeight}|${cs.letterSpacing}|${cs.whiteSpace}|${cs.getPropertyValue("-webkit-line-clamp")}|${text.clientWidth}|${full}`;
}

function remember(key: string, value: string): void {
  if (cache.size >= CACHE_LIMIT) cache.clear();
  cache.set(key, value);
}

// Every read of a pass happens before the writes that follow it, and the cut points of all tiles are searched in lockstep.
function fitAll(texts: HTMLElement[]): void {
  for (const t of texts) show(t, t.dataset.full ?? "");
  const jobs = new Map<string, Job>();
  for (const t of texts) {
    const full = t.dataset.full ?? "";
    const ext = extOf(full);
    if (!ext || !overflows(t)) continue;
    const key = cacheKey(t, full);
    const shared = jobs.get(key);
    if (shared) { shared.texts.push(t); continue; }
    const stem = full.slice(0, -ext.length);
    jobs.set(key, { texts: [t], key, stem, ext, low: 0, high: stem.length, mid: 0 });
  }
  let active: Job[] = [];
  for (const job of jobs.values()) {
    const hit = cache.get(job.key);
    if (hit === undefined) active.push(job);
    else for (const t of job.texts) show(t, hit);
  }
  while (active.length) {
    const searching: Job[] = [];
    for (const job of active) {
      if (job.low >= job.high) continue;
      job.mid = Math.ceil((job.low + job.high) / 2);
      show(job.texts[0]!, candidate(job, job.mid));
      searching.push(job);
    }
    for (const job of searching) {
      if (overflows(job.texts[0]!)) job.high = job.mid - 1;
      else job.low = job.mid;
    }
    active = searching.filter((j) => j.low < j.high);
  }
  for (const job of jobs.values()) {
    if (cache.has(job.key)) continue;
    const result = candidate(job, job.low);
    remember(job.key, result);
    for (const t of job.texts) show(t, result);
  }
}

// Measured once laid out and again whenever the tile changes width; a tile taken out of the page by a repaint is let go.
const observer = new ResizeObserver((entries) => {
  const live: HTMLElement[] = [];
  for (const e of entries) {
    if (!e.target.isConnected) observer.unobserve(e.target);
    else if (e.target instanceof HTMLElement) live.push(e.target);
  }
  fitAll(live);
});

export function keepExtensionInSight(text: HTMLElement, name: string): HTMLElement {
  text.dataset.full = name;
  text.title = name;
  observer.observe(text);
  return text;
}
