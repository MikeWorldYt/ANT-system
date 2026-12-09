// The groups of the open dry run as the batch shows them: where each one goes, how it reads and what can be changed in it.
import { plural } from "../../services/plural";
import { inDownloads, type PlannedFile } from "../../services/ipc/types";
import { batch } from "./batch";
import { projectPrefix } from "./batch-overrides";

export interface BatchGroup {
  key: string;
  files: PlannedFile[];
  project: string | null;
  entry: string | null;
  // Two dictionary entries that reach one folder share a group, and an edit could not tell which one it is for.
  mixed: boolean;
  target: string[] | null;
  // The target's last folder is created by the run.
  fresh: boolean;
  exists: boolean;
  // The header reads lead + name + tail; only the name is edited.
  lead: string;
  name: string;
  tail: string;
}

// "PJ.*_", "PJ.006_", "*." and "05." are the part of a planned folder the app numbers itself.
const HEAD = /^(?:[A-Za-z]+\.(?:\*|\d+)_|(?:\*|\d+)\.)\s*/;

export const titleOf = (segment: string): string => segment.trim().replace(HEAD, "");

// A bare title that would read as an id ("12.Angry Men") needs its own wildcard id.
export function withTitle(segment: string, title: string): string {
  const head = HEAD.exec(segment.trim())?.[0] ?? "";
  return head === "" && HEAD.test(title) ? `*.${title}` : `${head}${title}`;
}

// The planned folder that keeps a local subfolder's name once it is created in the storage.
export function segmentFor(name: string): string {
  const worknode = /^(PJ|PR|HW|CR|TK)(?:\.\d+)?_(.+)$/.exec(name);
  return worknode ? `${worknode[1]}.*_${worknode[2]}` : `*.${name.replace(/^\d{2}\.\s*/, "")}`;
}

// A project keeps its planned name as key, whatever it is renamed to.
export const groupKey = (row: PlannedFile): string | null => (row.project !== null ? `project:${row.project}` : row.folder);

// The folder a row is filed in when it stays inside the batch folder.
export const localHome = (row: PlannedFile): string | null => row.folder ?? row.projectName ?? row.project;

function describe(key: string, files: PlannedFile[]): BatchGroup {
  const row = files[0]!;
  const { target, project, entry } = row;
  const fresh = target !== null && row.create;
  const home = localHome(row) ?? "";
  // In a review folder the sort never fills a folder that is there: it creates a numbered one beside it.
  const exists = target ? !fresh : (batch?.dirs.has(home.toLowerCase()) ?? false) && (project === null || inDownloads(batch?.folder ?? []));
  const prefix = project === null || target ? "" : projectPrefix(home);
  const above = target?.slice(0, -1).map((p) => `${p}/`).join("") ?? "";
  const last = target?.at(-1) ?? "";
  return {
    key,
    files,
    project,
    entry,
    mixed: files.some((f) => f.entry !== entry),
    target,
    fresh,
    exists,
    lead: target ? `→ /${above}` : `${exists ? "→ " : ""}${prefix}`,
    name: target ? (fresh ? titleOf(last) : last) : home.slice(prefix.length),
    tail: `/${fresh ? " (new)" : ""} (${plural(files.length, "file")})`,
  };
}

export const groupTitle = (g: BatchGroup): string => `${g.lead.replace(/^→ /, "")}${g.name}`;

export const canRename = (g: BatchGroup): boolean => !g.mixed && (g.project !== null || !g.exists);

// Folders already in the batch folder first, then the ones the run creates there, then moves to nodes and to nodes it creates;
// within each, track order, so 300. comes before 400. and 400. before 400./01.
const rank = (g: BatchGroup): number => (g.target ? 2 : 0) + (g.exists ? 0 : 1);

export function batchGroups(rows: PlannedFile[]): BatchGroup[] {
  const found = new Map<string, PlannedFile[]>();
  for (const row of rows) {
    const key = groupKey(row);
    if (key === null) continue;
    const files = found.get(key);
    if (files) files.push(row);
    else found.set(key, [row]);
  }
  return [...found].map(([key, files]) => describe(key, files)).sort((a, b) => rank(a) - rank(b) || groupTitle(a).localeCompare(groupTitle(b), undefined, { numeric: true, sensitivity: "base" }));
}
