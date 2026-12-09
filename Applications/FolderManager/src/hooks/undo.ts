// Ctrl+Z undoes the newest action the app can take back: a deletion waiting in the trash, a move, or a project sort run here.
import * as api from "../services/ipc/api";
import { reportError, setStatus } from "../components/organisms/bars/status-line";
import { undoProjectSort } from "./automations/sort-projects";
import { applyMutation, mergeMutations, refresh } from "./ops";
import { select, setBusy, state } from "../services/store/state";
import { plural } from "../services/plural";
import { readPref, savePref } from "../services/store/prefs";
import { relist } from "./relist";
import { inSystem, type Mutation, type PlacedFile } from "../services/ipc/types";

interface FolderMove {
  now: string[];
  parent: string[];
  name: string;
}

interface FileMove {
  now: string[];
  parent: string[];
}

// A move into a native folder; the path brings it back into the storage, which knows no native paths.
interface NativeMove {
  now: string[];
  path: string;
  parent: string[];
}

type Action = { kind: "delete"; count: number } | { kind: "folders"; moves: FolderMove[] } | { kind: "files"; moves: FileMove[] } | { kind: "native"; moves: NativeMove[] } | { kind: "sort" };

const MAX_ENTRIES = 20;
const PREF = "fm.undo";
// An older move is no longer what the user means by Ctrl+Z.
const MAX_AGE_MS = 24 * 60 * 60 * 1000;

type Entry = Action & { at: number };
let history: Entry[] = [];
let loadedRoot: string | null = null;

// Paths are relative to their storage, so each storage keeps its own history.
function sync(): void {
  const root = state.tree?.root ?? "";
  if (root !== loadedRoot) {
    loadedRoot = root;
    history = load(root);
  }
  history = history.filter((e) => Date.now() - e.at < MAX_AGE_MS);
}

function load(root: string): Entry[] {
  const raw = readPref(`${PREF}:${root}`);
  if (!raw) return [];
  try {
    const saved: unknown = JSON.parse(raw);
    return Array.isArray(saved) ? (saved as Entry[]) : [];
  } catch (e) {
    console.warn("Undo history unreadable", e);
    return [];
  }
}

// Closing the app sends held deletions to the Recycle Bin and a later sort may run elsewhere, so only moves are kept.
const save = (): void => savePref(`${PREF}:${loadedRoot ?? ""}`, JSON.stringify(history.filter((e) => e.kind === "folders" || e.kind === "files" || e.kind === "native")));

function push(action: Action): void {
  sync();
  history = [...history, { ...action, at: Date.now() }].slice(-MAX_ENTRIES);
  save();
}

export const noteDeleted = (count: number): void => push({ kind: "delete", count });
export const noteSorted = (): void => push({ kind: "sort" });

export function noteFolderMoves(moves: FolderMove[]): void {
  if (moves.length > 0) push({ kind: "folders", moves });
}

export function noteNativeMoves(moves: NativeMove[]): void {
  if (moves.length > 0) push({ kind: "native", moves });
}

// Placement may number a name that was taken ("a (2).txt"), so each source is matched to the placed name it became.
export function noteFileMoves(sources: string[][], placed: PlacedFile[]): void {
  const left = placed.filter((p) => !p.copied);
  const moves: FileMove[] = [];
  for (const source of sources) {
    const name = source.at(-1) ?? "";
    const at = left.findIndex((p) => p.name === name || numberedFrom(name).test(p.name));
    if (at < 0) continue;
    const [p] = left.splice(at, 1);
    moves.push({ now: [...p.folder, p.name], parent: source.slice(0, -1) });
  }
  if (moves.length > 0) push({ kind: "files", moves });
}

// Mirrors the backend's free name: a leading dot starts a hidden name, not an extension.
function numberedFrom(name: string): RegExp {
  const dot = name.lastIndexOf(".");
  const [stem, ext] = dot > 0 ? [name.slice(0, dot), name.slice(dot)] : [name, ""];
  const esc = (s: string) => s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  return new RegExp(`^${esc(stem)} \\(\\d+\\)${esc(ext)}$`);
}

// An open batch answers Ctrl+Z itself; it registers here because importing it would close a cycle.
let claim: (() => boolean) | null = null;
export const claimUndo = (fn: () => boolean): void => void (claim = fn);

export async function undoLast(): Promise<void> {
  if (claim?.()) return;
  sync();
  const entry = history.at(-1);
  if (!entry) return setStatus("info", "Nothing to undo.");
  if (state.busy) return;
  if (entry.kind === "delete") return undoDelete(entry);
  history.pop();
  save();
  if (entry.kind === "sort") {
    if (!(await undoProjectSort())) history.push(entry);
    return;
  }
  setBusy(true);
  try {
    if (entry.kind === "folders") await undoFolderMoves(entry.moves);
    else if (entry.kind === "native") await undoNativeMoves(entry.moves);
    else await undoFileMoves(entry.moves);
  } catch (e) {
    reportError("error", e, "Undo");
  } finally {
    setBusy(false);
  }
}

async function undoDelete(entry: { kind: "delete"; count: number }): Promise<void> {
  try {
    const back = await api.undoDelete();
    entry.count -= 1;
    if (!back || back.left === 0 || entry.count <= 0) history.pop();
    if (!back) return setStatus("info", "The deleted items are no longer held for Ctrl+Z.");
    await refresh();
    select(back.relParts);
    const more = back.left > 0 ? ` Ctrl+Z again restores ${back.left} more.` : "";
    setStatus("info", `Restored "${back.relParts.at(-1) ?? ""}".${more}`);
  } catch (e) {
    history.pop();
    reportError("error", e, "Undo");
  }
}

// The last move goes back first, so a folder moved inside another moved one finds its old parent again.
async function undoFolderMoves(moves: FolderMove[]): Promise<void> {
  const done: Mutation[] = [];
  const failures: string[] = [];
  for (const move of [...moves].reverse()) {
    try {
      done.push(await api.moveFolder(move.now, move.parent, false, move.name));
    } catch (e) {
      failures.push(api.describeError(e));
    }
  }
  if (done.length > 0) await applyMutation(mergeMutations(done));
  if (failures.length > 0) return setStatus("error", `Undo: ${failures.join(". ")}`);
  if (done.some((m) => m.warnings.length > 0)) return;
  const first = moves[0];
  setStatus("info", moves.length === 1 && first ? `Moved "${first.name}" back to "${first.parent.at(-1) ?? ""}".` : `Moved ${plural(moves.length, "folder")} back.`);
}

async function undoNativeMoves(moves: NativeMove[]): Promise<void> {
  const done: Mutation[] = [];
  const failures: string[] = [];
  let back = 0;
  for (const move of moves) {
    try {
      if (inSystem(move.parent)) {
        const { placed, failures: failed } = await api.placeInNative(move.parent, [move.now], [], false);
        back += placed.length;
        failures.push(...failed);
      } else {
        const { mutation, placed } = await api.dropFiles(move.parent, [move.path]);
        done.push(mutation);
        back += placed.length;
      }
    } catch (e) {
      failures.push(api.describeError(e));
    }
  }
  if (done.length > 0) await applyMutation(mergeMutations(done), null, false);
  await relist([...moves.map((m) => m.now.slice(0, -1)), ...moves.map((m) => m.parent)].filter((p) => p.length > 0), true);
  if (failures.length > 0) return setStatus("error", `Undo: ${failures.join(". ")}`);
  if (done.some((m) => m.warnings.length > 0)) return;
  setStatus("info", `Moved ${plural(back, "item")} back.`);
}

async function undoFileMoves(moves: FileMove[]): Promise<void> {
  const byParent = new Map<string, FileMove[]>();
  for (const move of moves) byParent.set(move.parent.join("/"), [...(byParent.get(move.parent.join("/")) ?? []), move]);
  const done: Mutation[] = [];
  let back = 0;
  let failure: unknown = null;
  for (const group of byParent.values()) {
    try {
      const { mutation, placed } = await api.moveFilesIn(group.map((m) => m.now), group[0]?.parent ?? [], false);
      done.push(mutation);
      back += placed.length;
    } catch (e) {
      failure = e;
    }
  }
  if (done.length > 0) await applyMutation(mergeMutations(done), null, false);
  if (failure !== null) return reportError("error", failure, "Undo");
  if (done.some((m) => m.warnings.length > 0)) return;
  setStatus("info", `Moved ${plural(back, "item")} back.`);
}
