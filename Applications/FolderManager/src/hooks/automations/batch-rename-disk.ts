// Renames several files of one folder as a single step: checked first, ordered so chains and swaps work, and put back if one fails.
import * as api from "../../services/ipc/api";
import { extOf } from "../../components/molecules/keep-extension";
import { inSystem, type Mutation, type TreeNode } from "../../services/ipc/types";

export interface NamePair {
  from: string;
  to: string;
}

export interface Moved {
  // Files that ended under another name, by the old one; after a failure, only those that could not be put back.
  names: Map<string, string>;
  changes: Mutation[];
  error: unknown;
}

export const low = (name: string): string => name.toLowerCase();

export const listed = async (folder: string[]): Promise<Map<string, TreeNode>> => new Map((await api.listChildren(folder)).map((n) => [n.name, n]));

// Pairs whose new name belongs to something the same step does not move away.
export function takenPairs<T extends NamePair>(pairs: T[], nodes: Map<string, TreeNode>): T[] {
  const held = new Set([...nodes.keys()].map(low));
  for (const p of pairs) held.delete(low(p.from));
  return pairs.filter((p) => held.has(low(p.to)));
}

const DEVICE = /^(con|prn|aux|nul|com[1-9]|lpt[1-9])(\.|$)/i;

function invalid({ from, to }: NamePair): string | null {
  if (!to || to === extOf(from)) return `"${from}" would be left without a name.`;
  if (/[\\/:*?"<>|]/.test(to)) return `"${to}": a file name cannot have \\ / : * ? " < > |`;
  if (/\p{Cc}/u.test(to)) return `"${to}" has a character that cannot be used in a file name.`;
  if (to.endsWith(".")) return `"${to}": a file name cannot end with a dot.`;
  if (to.startsWith(".") && !from.startsWith(".")) return `"${to}": a name that starts with a dot would hide the file.`;
  if (DEVICE.test(to) || /^\.ant(-trash)?$/i.test(to)) return `"${to}" is a reserved name.`;
  return to.length > 255 ? `"${from}" would get a name longer than 255 characters.` : null;
}

export function renameProblem(pairs: NamePair[], nodes: Map<string, TreeNode>): string | null {
  for (const pair of pairs) {
    const problem = invalid(pair);
    if (problem) return problem;
  }
  const seen = new Set<string>();
  for (const { to } of pairs) {
    if (seen.has(low(to))) return `Two files would be named "${to}".`;
    seen.add(low(to));
  }
  const [taken] = takenPairs(pairs, nodes);
  return taken ? `"${taken.from}" cannot be named "${taken.to}": that name is already in the folder.` : null;
}

export async function renameAll(folder: string[], pairs: NamePair[]): Promise<Moved> {
  const jobs = pairs.filter((p) => p.from !== p.to).map((p) => ({ ...p, at: p.from }));
  type Job = (typeof jobs)[number];
  const changes: Mutation[] = [];
  const steps: { job: Job; was: string }[] = [];
  const step = async (job: Job, name: string): Promise<void> => {
    const parts = [...folder, job.at];
    const done = (): void => {
      steps.push({ job, was: job.at });
      job.at = name;
    };
    try {
      if (inSystem(parts)) await api.renameDownload(parts, name);
      else changes.push(await api.renameFile(parts, name));
    } catch (e) {
      // The backend can fail after the file already moved, and that rename must be put back too.
      const now = await listed(folder).catch((listing: unknown) => console.warn("The folder could not be read after a failed rename", listing));
      if (now?.has(name) && !now.has(job.at)) done();
      throw e;
    }
    done();
  };
  let error: unknown = null;
  try {
    let waiting = jobs;
    while (waiting.length > 0) {
      const held = new Set(jobs.map((j) => low(j.at)));
      const free = waiting.filter((j) => low(j.to) === low(j.at) || !held.has(low(j.to)));
      const [first] = waiting;
      // Names that wait for each other in a ring need one file out of the way.
      if (free.length === 0 && first) await step(first, `fm-rename-${Date.now().toString(36)}-${steps.length}${extOf(first.from)}`);
      for (const job of free) await step(job, job.to);
      waiting = waiting.filter((j) => j.at !== j.to);
    }
  } catch (e) {
    error = e ?? new Error("The rename failed");
    for (const { job, was } of [...steps].reverse()) {
      try {
        await step(job, was);
      } catch (back) {
        console.warn(`"${job.at}" could not go back to "${was}"`, back);
      }
    }
  }
  return { names: new Map(jobs.filter((j) => j.at !== j.from).map((j) => [j.from, j.at])), changes, error };
}
