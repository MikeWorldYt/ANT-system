// A name split around the words a search found in it, so the matching parts can be marked.
import { el } from "../dom";

export function markTerms(text: string, terms: string[]): (Node | string)[] {
  const low = text.toLowerCase();
  const spans: [number, number][] = [];
  for (const term of terms) {
    for (let at = low.indexOf(term); at >= 0 && term !== ""; at = low.indexOf(term, at + term.length)) spans.push([at, at + term.length]);
  }
  spans.sort((a, b) => a[0] - b[0]);
  const parts: (Node | string)[] = [];
  let done = 0;
  for (const [from, to] of spans) {
    if (to <= done) continue;
    const start = Math.max(from, done);
    if (start > done) parts.push(text.slice(done, start));
    parts.push(el("mark", { class: "name-hit" }, text.slice(start, to)));
    done = to;
  }
  return done < text.length || parts.length === 0 ? [...parts, text.slice(done)] : parts;
}
