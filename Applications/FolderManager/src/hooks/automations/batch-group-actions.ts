// Renames a batch group or sends it elsewhere: a dictionary group by its entry's heading, a project group by an override of the open dry run.
import * as api from "../../services/ipc/api";
import { isFmError, type TreeNode } from "../../services/ipc/types";
import { state } from "../../services/store/state";
import { pickInsideDialog } from "../../components/organisms/dialogs/pick-inside/pick-inside-dialog";
import { reportError, setStatus } from "../../components/organisms/bars/status-line";
import { batch, overrideProject, replanBatch } from "./batch";
import { projectPrefix } from "./batch-overrides";
import { groupTitle, segmentFor, titleOf, withTitle, type BatchGroup } from "./batch-groups";

export function nameProblem(name: string): string | null {
  if (/[\\/:*?"<>|]/.test(name)) return 'A folder name cannot have \\ / : * ? " < > |';
  if (name.includes("%%")) return "A folder name here cannot have %%, which opens a note in the dictionary";
  if (name.endsWith(".")) return "A folder name cannot end with a dot";
  return /[^\s-]/.test(name) ? null : "A folder name needs at least one letter or number";
}

const shown = (target: string[], planned: boolean): string => `/${(planned ? [...target.slice(0, -1), titleOf(target.at(-1) ?? "")] : target).join("/")}`;

// The path is already in the message, so a refusal adds only its reason.
function refused(target: string[], planned: boolean, e: unknown): void {
  const why = isFmError(e) && (e.kind === "invalidName" || e.kind === "invalidPath") ? e.reason : api.describeError(e);
  setStatus("error", `The group cannot go to ${shown(target, planned)}: ${why}.`);
}

// A planned folder has no number yet, so it is compared by its title and whether it is a worknode.
function samePlace(a: string[], b: string[], planned: boolean): boolean {
  const last = (p: string[]): string => `${/^[A-Za-z]+\.(?:\*|\d+)_/.test(p.at(-1) ?? "")}:${titleOf(p.at(-1) ?? "")}`;
  const key = (p: string[]): string => (planned ? [...p.slice(0, -1), last(p)] : p).join("/").toLowerCase();
  return key(a) === key(b);
}

// Two entries on one folder would share a group that can no longer be edited apart.
const takenBy = (entry: string, target: string[], planned: boolean): boolean =>
  batch?.rows.some((r) => r.entry !== null && r.entry !== entry && r.target !== null && samePlace(r.target, target, planned || r.create)) ?? false;

async function renameEntry(entry: string, to: string, target: string[] | null, planned: boolean): Promise<void> {
  const open = batch;
  if (!open) return;
  if (target && takenBy(entry, target, planned)) {
    setStatus("error", `Another dictionary group already goes to ${shown(target, planned)}. Join both entries in the dictionary instead.`);
    return;
  }
  try {
    await api.renameDictionaryEntry(open.folder, entry, to);
  } catch (e) {
    if (target) refused(target, planned, e);
    else reportError("error", e, "Dictionary");
    return;
  }
  if (batch === open) await replanBatch(open.picks);
}

async function renameProject(project: string, name: string): Promise<void> {
  const parent = batch?.overrides[project]?.parent;
  // Typing the planned name back leaves nothing to override.
  const own = name === project.slice(projectPrefix(project).length) ? {} : { name };
  await overrideProject(project, parent ? { ...own, parent } : "name" in own ? own : null);
}

export async function renameGroup(group: BatchGroup, name: string): Promise<void> {
  const { entry, target, project } = group;
  if (project !== null) return renameProject(project, name);
  if (entry === null) return;
  if (!target) return renameEntry(entry, name, null, false);
  // Only the last segment changes, so a heading written with wildcards or from its own folder stays that way.
  const heading = entry.replace(/[/\s]+$/, "");
  const cut = heading.lastIndexOf("/") + 1;
  const segment = withTitle(heading.slice(cut), name);
  await renameEntry(entry, `${heading.slice(0, cut)}${segment}`, [...target.slice(0, -1), segment], true);
}

export async function sendGroup(group: BatchGroup): Promise<void> {
  const open = batch;
  if (!open) return;
  const { project, entry } = group;
  const planned = project !== null || !group.exists;
  const storage = { name: state.tree?.root.split(/[\\/]/).filter(Boolean).at(-1) ?? "Storage", relParts: [] } as unknown as TreeNode;
  const picked = await pickInsideDialog(storage, true, group.target?.slice(0, -1), { title: planned ? `Create "${group.name}" in…` : "Send the files to…", where: "storage" });
  if (picked === undefined || batch !== open) return;
  const parent = picked.split("/");
  const target = planned ? [...parent, group.target?.at(-1) ?? segmentFor(groupTitle(group))] : parent;
  if (group.target?.join("/") === target.join("/")) {
    setStatus("info", "The group already goes there.");
    return;
  }
  // The batch folder is where the sort makes the project anyway, and only there it can be undone.
  if (project !== null && picked === open.folder.join("/")) {
    const name = open.overrides[project]?.name;
    return overrideProject(project, name === undefined ? null : { name });
  }
  if (project === null) {
    if (entry !== null) await renameEntry(entry, `@/${target.join("/")}`, target, planned);
    return;
  }
  try {
    await api.checkBatchTarget(open.folder, target, true);
  } catch (e) {
    refused(target, true, e);
    return;
  }
  if (batch === open) await overrideProject(project, { ...open.overrides[project], parent });
}

export const isOverridden = (group: BatchGroup): boolean => group.project !== null && !!batch && (batch.overrides[group.project] !== undefined || [...batch.assigned.values()].includes(group.project));

export async function resetGroup(group: BatchGroup): Promise<void> {
  if (group.project !== null) await overrideProject(group.project, null, true);
}

export function openGroupFolder(group: BatchGroup): void {
  if (batch) void api.openNode(group.target ?? [...batch.folder, groupTitle(group)]).catch((e: unknown) => reportError("error", e));
}
