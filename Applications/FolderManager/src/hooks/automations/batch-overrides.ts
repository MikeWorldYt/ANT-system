// The names and destinations the user gave to project groups: no dictionary entry holds them, so every new dry run gets them again.
import type { PlannedFile } from "../../services/ipc/types";

export interface ProjectOverride {
  // The title alone, without its "PJ_".
  name?: string;
  // The storage folder the project is created in, instead of the batch folder.
  parent?: string[];
}

// Keyed by the planned project name, so two projects given one name are still told apart.
export type Overrides = Record<string, ProjectOverride>;

export const projectPrefix = (project: string): string => /^[A-Z]+_/.exec(project)?.[0] ?? "";

export function applyOverrides(rows: PlannedFile[], overrides: Overrides): void {
  for (const row of rows) {
    const own = row.project === null ? undefined : overrides[row.project];
    if (row.project === null || !own) continue;
    const prefix = projectPrefix(row.project);
    if (own.name !== undefined) row.projectName = `${prefix}${own.name}`;
    if (!own.parent) continue;
    row.target = [...own.parent, `${prefix.slice(0, -1)}.*_${own.name ?? row.project.slice(prefix.length)}`];
    row.folder = row.target.join("/");
    row.create = true;
  }
}
