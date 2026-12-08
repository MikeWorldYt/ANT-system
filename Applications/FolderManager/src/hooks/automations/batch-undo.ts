// Quick renames made inside an open batch, and the Ctrl+Z that takes them back; the stack lives and dies with the batch.
import { reportError, setStatus } from "../../components/organisms/bars/status-line";
import { plural } from "../../services/plural";
import { inSystem, type TreeNode } from "../../services/ipc/types";
import { keyOf, notify, state } from "../../services/store/state";
import { applyMutation, mergeMutations } from "../ops";
import { relistSystem } from "../relist";
import { currentSplit } from "../split";
import { claimUndo } from "../undo";
import { batch, followRenames, type ParkedBatch, type Renamed } from "./batch";
import { listed, renameAll, takenPairs, type Moved, type NamePair } from "./batch-rename-disk";

type Picked = Pick<typeof state, "selectedKey" | "selectedKeys" | "via">;

const picked = (): Picked => ({ selectedKey: state.selectedKey, selectedKeys: state.selectedKeys, via: state.via });

function follow(from: Picked, folder: string[], names: Map<string, string>): Picked {
  const keys = new Map([...names].map(([a, b]) => [keyOf([...folder, a]), keyOf([...folder, b])]));
  const to = (key: string | null): string | null => (key === null ? null : (keys.get(key) ?? key));
  return { selectedKey: to(from.selectedKey), selectedKeys: from.selectedKeys.map((k) => keys.get(k) ?? k), via: to(from.via) };
}

async function rename(open: ParkedBatch, pairs: NamePair[]): Promise<Moved> {
  // Held without a repaint, which would replace the tile under a click that is still going on; watchers wait for it.
  const owner = !state.busy;
  if (owner) state.busy = true;
  const right = currentSplit()?.right;
  const before = picked();
  try {
    const moved = await renameAll(open.folder, pairs);
    if (moved.names.size === 0) return moved;
    const keep = (): void => {
      // A relist halfway through many renames drops part of the selection, so it comes from before them; after a single one the user may have clicked elsewhere.
      Object.assign(state, follow(pairs.length > 1 && currentSplit()?.right === right ? before : picked(), open.folder, moved.names));
      const other = currentSplit()?.other;
      if (other) Object.assign(other, follow(other, open.folder, moved.names));
    };
    try {
      if (inSystem(open.folder)) {
        // A native relist prunes the selection against its old list, so the new keys go in after it.
        try {
          await relistSystem(open.folder[0]);
        } finally {
          keep();
        }
      } else {
        keep();
        if (moved.changes.length > 0) await applyMutation(mergeMutations(moved.changes), null, false);
      }
    } catch (e) {
      reportError("warning", e, "Refresh");
    }
    await followRenames(open, moved.names);
    return moved;
  } finally {
    if (owner) state.busy = false;
    notify();
  }
}

// "undone" left every file as it was; "stuck" means some could not be put back.
export async function quickRename(open: ParkedBatch, pairs: NamePair[]): Promise<"done" | "undone" | "stuck"> {
  const stamps = new Map(pairs.map((p) => [p.from, open.files.get(p.from)?.stamps]));
  const { names, error } = await rename(open, pairs);
  if (names.size > 0) open.renames.push([...names].map(([from, to]) => ({ from, to, stamps: stamps.get(from) })));
  if (error === null) return "done";
  reportError("error", error, names.size > 0 ? `Rename stopped; ${plural(names.size, "file")} could not get the old name back (Ctrl+Z tries again)` : pairs.length > 1 ? "No file was renamed" : undefined);
  return names.size > 0 ? "stuck" : "undone";
}

// Another file may have landed under the name since; Windows can hand it the old creation date or the file may have been edited, so either match counts.
function isSame(node: TreeNode | undefined, { stamps }: Renamed): boolean {
  if (!node?.file) return false;
  const now = node.stamps;
  return !stamps || (stamps.created !== null && stamps.created === now.created) || (stamps.modified === now.modified && stamps.size === now.size);
}

// A refused file keeps its name, so the older steps that led to it must not touch whatever holds those names now.
function forget(older: Renamed[][], refused: Renamed[]): void {
  for (const { from } of refused) {
    let name = from;
    for (const step of [...older].reverse()) {
      const at = step.findIndex((p) => p.to === name);
      if (at >= 0) name = step.splice(at, 1)[0]?.from ?? name;
    }
  }
}

async function undoStep(open: ParkedBatch, step: Renamed[]): Promise<void> {
  const nodes = await listed(open.folder);
  const gone = step.filter((p) => !isSame(nodes.get(p.to), p));
  let back = step.filter((p) => !gone.includes(p)).map((p) => ({ from: p.to, to: p.from, entry: p }));
  const taken: Renamed[] = [];
  // Each refused file keeps holding its name, which can refuse another.
  for (let bad = takenPairs(back, nodes); bad.length > 0; bad = takenPairs(back, nodes)) {
    taken.push(...bad.map((p) => p.entry));
    back = back.filter((p) => !bad.includes(p));
  }
  if (back.length > 0) {
    const { names, error } = await rename(open, back);
    if (error !== null) {
      for (const p of step) p.to = names.get(p.to) ?? p.to;
      open.renames = open.renames.map((s) => (s === step ? s.filter((p) => p.to !== p.from) : s)).filter((s) => s.length > 0);
      reportError("error", error, "Undo");
      return;
    }
  }
  open.renames = open.renames.filter((s) => s !== step);
  forget(open.renames, [...gone, ...taken]);
  open.renames = open.renames.filter((s) => s.length > 0);
  const refused = [
    ...(gone[0] ? [gone.length === 1 ? `"${gone[0].to}" is no longer there` : `${gone.length} files are no longer there`] : []),
    ...(taken[0] ? [taken.length === 1 ? `the name "${taken[0].from}" is taken now` : `${taken.length} old names are taken now`] : []),
  ].join("; ");
  const done = back.length === 1 ? `Renamed back to "${back[0]?.to ?? ""}".` : `Renamed ${plural(back.length, "file")} back.`;
  if (refused) setStatus("warning", back.length > 0 ? `${done} Not all: ${refused}.` : `Cannot undo the rename: ${refused}.`);
  else setStatus("info", done);
}

let undoing = false;

// While a batch is open Ctrl+Z is its own, even with nothing left, so it never reaches an older action the user is not looking at.
export function installBatchUndo(): void {
  claimUndo(() => {
    if (!batch) return false;
    const step = batch.renames.at(-1);
    if (!step) setStatus("info", "Nothing to undo in this batch");
    else if (!undoing && !state.busy) {
      undoing = true;
      undoStep(batch, step)
        .catch((e: unknown) => reportError("error", e, "Undo"))
        .finally(() => (undoing = false));
    }
    return true;
  });
}
