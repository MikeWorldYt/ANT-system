// The text behind renaming several tiles at once: every name has its own caret, and each edit is an operation done from there.
import { extOf } from "../../molecules/keep-extension";

export type Side = "prefix" | "suffix";

interface Snap {
  stem: string;
  anchor: number;
  head: number;
}

// The extension stays out of the editable stem, so nothing typed can drop it.
export interface Line extends Snap {
  name: string;
  ext: string;
  clip: string;
  history: Snap[];
}

// A suffix goes before any " (2)" copy counter, so the file keeps its place among its copies.
export const tailOf = (stem: string): number => stem.length - (/ \(\d+\)$/.exec(stem)?.[0].length ?? 0);

const snap = ({ stem, anchor, head }: Snap): Snap => ({ stem, anchor, head });

export const rangeOf = ({ anchor, head }: Snap): [number, number] => [Math.min(anchor, head), Math.max(anchor, head)];

export function withText(s: Snap, text: string): Snap {
  const [a, b] = rangeOf(s);
  return { stem: `${s.stem.slice(0, a)}${text}${s.stem.slice(b)}`, anchor: a + text.length, head: a + text.length };
}

// The plain name opens the history, so Ctrl+Z also takes back the text the menu put in.
export function newLine(name: string, side: Side, text: string): Line {
  const ext = extOf(name);
  const stem = name.slice(0, name.length - ext.length);
  const at = side === "prefix" ? 0 : tailOf(stem);
  const plain: Snap = { stem, anchor: at, head: at };
  const now = withText(plain, text);
  return { ...now, name, ext, clip: "", history: text ? [plain, now] : [plain] };
}

export const hasText = (name: string, side: Side, text: string): boolean => {
  const { stem } = newLine(name, side, "");
  return side === "prefix" ? stem.startsWith(text) : stem.slice(0, tailOf(stem)).endsWith(text);
};

// Trimmed only when edited, so a name with odd spaces that nobody touched counts as unchanged.
export const finalName = (line: Line): string => (line.stem + line.ext === line.name ? line.name : `${line.stem}${line.ext}`.trim());

const letters = new Intl.Segmenter(undefined, { granularity: "grapheme" });
const WORD_AHEAD = /^(?:[\p{L}\p{N}\p{M}_]+|[^\p{L}\p{N}\p{M}_\s]+)?\s*/u;
const WORD_BEHIND = /(?:[\p{L}\p{N}\p{M}_]+|[^\p{L}\p{N}\p{M}_\s]+)?\s*$/u;

function stepFrom({ stem, head }: Snap, dir: -1 | 1, word: boolean): number {
  const rest = dir < 0 ? stem.slice(0, head) : stem.slice(head);
  const taken = word ? (dir < 0 ? WORD_BEHIND : WORD_AHEAD).exec(rest)?.[0] : [...letters.segment(rest)].at(dir < 0 ? -1 : 0)?.segment;
  return head + dir * (taken?.length ?? 0);
}

export function moveTo(line: Line, to: number, extend: boolean): void {
  line.head = Math.min(Math.max(to, 0), line.stem.length);
  if (!extend) line.anchor = line.head;
}

export function arrow(line: Line, dir: -1 | 1, word: boolean, extend: boolean): void {
  const [a, b] = rangeOf(line);
  // A plain arrow on a selection only drops it, at the side it points to.
  moveTo(line, a !== b && !word && !extend ? (dir < 0 ? a : b) : stepFrom(line, dir, word), extend);
}

export function erase(line: Line, dir: -1 | 1, word: boolean): void {
  if (line.anchor === line.head) line.head = stepFrom(line, dir, word);
  Object.assign(line, withText(line, ""));
}

const GROUP_MS = 800;

// One history for all the names: every line keeps the same number of entries, so they never go out of step.
export function lineHistory(lines: () => Line[]): { note(kind: string): void; rest(): void; go(by: -1 | 1): void } {
  let at = (lines()[0]?.history.length ?? 1) - 1;
  let last = { kind: "", time: 0 };
  const rest = (): void => void (last = { kind: "", time: 0 });
  return {
    rest,
    note(kind) {
      if (lines().every((l) => l.stem === l.history[at]?.stem)) return;
      const now = Date.now();
      if (kind !== last.kind || now - last.time > GROUP_MS) at++;
      for (const l of lines()) l.history = [...l.history.slice(0, at), snap(l)];
      last = { kind, time: now };
    },
    go(by) {
      if (!lines()[0]?.history[at + by]) return;
      at += by;
      for (const l of lines()) Object.assign(l, l.history[at]);
      rest();
    },
  };
}
