// Drops in Batch mode: a file let go on a group is pinned to its dictionary entry, or joins its project for this batch; files from other apps land in the batch folder first.
import * as api from "../../services/ipc/api";
import { inDownloads } from "../../services/ipc/types";
import { state } from "../../services/store/state";
import { reportError, setStatus } from "../../components/organisms/bars/status-line";
import { dropFiles } from "../ops";
import { moveDragged } from "../folder-move";
import { batch, replanBatch } from "./batch";

// The loose files and the empty space outside the groups take drops that unpin a file or take it out of its project.
export const groupAt = (target: Element | null): HTMLElement | null =>
  target?.closest<HTMLElement>(".batch-box[data-home], .batch-loose") ?? (target?.closest(".batch-box") ? null : (target?.closest<HTMLElement>(".batch-scroll") ?? null));

const countOf = (files: string[]): string => (files.length === 1 ? (files[0] ?? "") : `${files.length} files`);

// Null takes the files out of their project and leaves them loose.
async function assign(files: string[], project: string | null): Promise<void> {
  if (!batch) return;
  for (const file of files) {
    batch.assigned.set(file, project);
    if (project !== null) batch.skipped.delete(file);
  }
  await replanBatch(batch.picks);
}

export async function dropOnGroup(group: HTMLElement, files: string[]): Promise<void> {
  if (!batch) return;
  const { entry, project } = group.dataset;
  const rows = new Map(batch.rows.map((r) => [r.file, r]));
  if (project !== undefined) {
    const joining = files.filter((f) => rows.get(f)?.project !== project);
    if (joining.length === 0) return;
    await assign(joining, project);
    const name = batch?.rows.find((r) => r.project === project)?.projectName ?? project;
    setStatus("info", `${countOf(joining)} ${joining.length === 1 ? "joins" : "join"} ${name} in this batch.`);
    return;
  }
  if (entry !== undefined) return pinTo(entry, files);
  // A file already taken out of its project stays loose; the rest go back to the dictionary rules.
  const leaving = files.filter((f) => (rows.get(f)?.project ?? null) !== null);
  const pinned = files.filter((f) => !leaving.includes(f) && batch?.assigned.get(f) !== null);
  if (leaving.length > 0) {
    await assign(leaving, null);
    setStatus("info", `${countOf(leaving)} left ${leaving.length === 1 ? "its" : "their"} project.`);
  }
  if (pinned.length > 0) await pinTo(null, pinned);
}

// No entry unpins: the files leave every `### files` list and the rules place them again.
async function pinTo(entry: string | null, files: string[]): Promise<void> {
  if (!batch) return;
  try {
    const open = batch;
    for (const file of files) {
      await api.pinDictionaryFile(open.folder, entry, file);
      open.assigned.delete(file);
    }
    if (batch !== open) return;
    const what = countOf(files);
    setStatus("info", entry ? `${what} now go to ${entry}.` : `${what} left their pinned group; the dictionary rules place them now.`);
    await replanBatch(batch.picks);
  } catch (e) {
    reportError("error", e, "Dictionary");
  }
}

const baseName = (path: string): string => path.split(/[\\/]/).pop() ?? path;

// A name that was taken lands numbered ("a (2).txt"), so only files that were not there before join the project, never the older one.
function landed(before: Set<string>, after: string[], paths: string[]): string[] {
  const plain = (name: string): string => name.replace(/ \(\d+\)(?=\.[^.]*$|$)/, "").toLowerCase();
  const dropped = new Set(paths.map((p) => plain(baseName(p))));
  return after.filter((n) => !before.has(n) && dropped.has(plain(n)));
}

// By default a drop on a group pins the files there too; the preference leaves them to the dictionary rules instead.
export async function dropIntoBatch(paths: string[], group: HTMLElement | null): Promise<void> {
  if (!batch) return;
  const folder = batch.folder;
  try {
    const files = async (): Promise<string[]> => (await api.listChildren(folder)).filter((c) => c.file).map((c) => c.name);
    // Read before the drop, as a redraw replaces the group's element.
    const { entry, project } = group?.dataset ?? {};
    const before = new Set(project === undefined ? [] : await files());
    const added = inDownloads(folder) ? await api.dropIntoDownloads(folder, paths) : (await dropFiles(folder, paths), paths.map(baseName));
    const joining = group && project !== undefined && state.settings.batchDropToGroup ? landed(before, await files(), paths) : [];
    if (group && joining.length > 0) await dropOnGroup(group, joining);
    else if (entry && state.settings.batchDropToGroup && added.length > 0) await pinTo(entry, added);
    else if (batch) await replanBatch(batch.picks);
  } catch (e) {
    reportError("error", e, "Drop");
  }
}

// A tile dropped on a folder of the other pane moves the file itself there, under its current name; it leaves the batch with it.
export async function moveOut(files: string[][], target: string[]): Promise<void> {
  if (!batch) return;
  try {
    await moveDragged(files, target, false);
    await replanBatch(batch.picks);
  } catch (e) {
    reportError("error", e, "Move");
  }
}
