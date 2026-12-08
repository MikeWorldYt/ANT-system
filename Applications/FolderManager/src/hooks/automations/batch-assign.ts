// Files dragged by hand into or out of a project group: only the open dry run knows them, so every new one gets them again.
import type { PlannedFile, TreeNode } from "../../services/ipc/types";

// By file name: the planned name of the project it joined, or null for one that left its project and stays loose.
export type Assignments = Map<string, string | null>;

export function applyAssignments(rows: PlannedFile[], assigned: Assignments): void {
  for (const row of rows) {
    const project = assigned.get(row.file);
    if (project !== undefined) Object.assign(row, { project, sure: true, projectName: null, folder: null, target: null, create: false, entry: null });
  }
}

// A renamed file keeps its place, and a name left over from a file that went away gives none to the one that takes it.
export function followAssignments(assigned: Assignments, names: Map<string, string>): Assignments {
  const given = new Set(names.values());
  return new Map([...assigned].filter(([n]) => names.has(n) || !given.has(n)).map(([n, project]) => [names.get(n) ?? n, project]));
}

function freeName(name: string, taken: Set<string>): string {
  if (!taken.has(name.toLowerCase())) return name;
  const dot = name.lastIndexOf(".");
  const [stem, ext] = dot > 0 ? [name.slice(0, dot), name.slice(dot)] : [name, ""];
  const base = stem.replace(/ \(\d+\)$/, "");
  let n = 2;
  while (taken.has(`${base} (${n})${ext}`.toLowerCase())) n++;
  return `${base} (${n})${ext}`;
}

// The run renames these files in the batch folder before it moves them, so each name must be free there as well as in its project.
export function freeNames(rows: PlannedFile[], assigned: Assignments, children: TreeNode[]): void {
  const listed = new Set(children.map((c) => c.name.toLowerCase()));
  const here = rows.filter((r) => r.project !== null || r.folder === null);
  for (const row of here) {
    if (!assigned.has(row.file) && !(row.project !== null && row.target)) continue;
    const own = row.file.toLowerCase();
    const taken = new Set([...listed].filter((n) => n !== own));
    for (const r of here) if (r !== row) taken.add(r.name.toLowerCase());
    row.name = freeName(row.name, taken);
  }
}
