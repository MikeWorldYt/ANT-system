// The address-bar `> go <code>` command: reaches a folder by its ANT ids alone, e.g. `go 203.w15`.
import type { TreeNode } from "../ipc/types";

export type Step = { kind: "id"; id: number; text: string } | { kind: "work"; num: number; text: string };

export interface Resolved {
  nodes: TreeNode[];
  missing: string | null;
  // The folder whose children must load before the walk can go on.
  pending: TreeNode | null;
}

const HINT_CODE = "203.w15";

const COMMAND = /^\s*>\s*go(?:\s+(.*?))?\s*$/i;
// "400. WORK" is written with a space after the dot on some storages.
const NUMBERED = /^(\d+)\.\s*/;
const WORK = /^([A-Za-z]+)\.(\d+)_/;

export const isCommand = (text: string): boolean => /^\s*>/.test(text);

// What follows the `>`, trimmed: a command name, or `go <code>`.
export const commandWordOf = (text: string): string => text.replace(/^\s*>\s*/, "").trim();

// The code after `go`, "" when there is none yet, null when the text is not a go command.
export function goCodeOf(text: string): string | null {
  const match = COMMAND.exec(text);
  return match ? (match[1] ?? "") : null;
}

export function parseCode(code: string): Step[] | string {
  const [first = "", ...rest] = code.split(".");
  if (!/^\d$|^\d{3}$/.test(first)) return `"${first}" must be a main node id: 1 or 3 digits, like 2 or 203`;
  const steps: Step[] = [{ kind: "id", id: Number(first.charAt(0)) * 100, text: `${first.charAt(0)}00` }];
  if (first.length === 3 && first.slice(1) !== "00") steps.push({ kind: "id", id: Number(first.slice(1)), text: first.slice(1) });
  for (const part of rest) {
    if (/^\d+$/.test(part)) steps.push({ kind: "id", id: Number(part), text: part });
    else if (/^w\d+$/i.test(part)) steps.push({ kind: "work", num: Number(part.slice(1)), text: part });
    else return `"${part}" must be a node id like 05 or a worknode like w15`;
  }
  return steps;
}

function match(level: TreeNode[], step: Step): TreeNode | null {
  const folders = level.filter((n) => !n.file && !n.ghost && !n.linked);
  if (step.kind === "id") return folders.find((n) => Number(NUMBERED.exec(n.name)?.[1] ?? NaN) === step.id) ?? null;
  const hits = folders.filter((n) => Number(WORK.exec(n.name)?.[2] ?? NaN) === step.num);
  // Trackers can share a number; the project one is the usual target.
  return hits.find((n) => WORK.exec(n.name)?.[1]?.toUpperCase() === "PJ") ?? hits[0] ?? null;
}

// Walks only what is already loaded, so it stays synchronous for the live suggestion.
export function resolveLoaded(steps: Step[], roots: TreeNode[]): Resolved {
  const nodes: TreeNode[] = [];
  for (const step of steps) {
    const parent = nodes.at(-1);
    if (parent?.children === null && parent.hasChildren) return { nodes, missing: null, pending: parent };
    const found = match(parent ? (parent.children ?? []) : roots, step);
    if (!found) {
      const what = step.kind === "work" ? `worknode "${step.text}"` : `"${step.text}"`;
      return { nodes, missing: parent ? `No ${what} in ${parent.name}` : `No main node ${step.text}`, pending: null };
    }
    nodes.push(found);
  }
  return { nodes, missing: null, pending: null };
}

// The folder the command names, or the message saying which part of the code found nothing.
export async function resolveGo(text: string, roots: TreeNode[], load: (n: TreeNode) => Promise<TreeNode[]>): Promise<TreeNode | string> {
  const code = goCodeOf(text);
  if (code === null) return `Unknown command. Try "> go ${HINT_CODE}"`;
  if (code === "") return `Type a code after go, e.g. "> go ${HINT_CODE}"`;
  const steps = parseCode(code);
  if (typeof steps === "string") return `go ${code}: ${steps}`;
  for (;;) {
    const r = resolveLoaded(steps, roots);
    if (r.missing !== null) return `go ${code}: ${r.missing}`;
    if (r.pending === null) return r.nodes.at(-1) ?? `go ${code}: nothing found`;
    r.pending.children = await load(r.pending);
  }
}
