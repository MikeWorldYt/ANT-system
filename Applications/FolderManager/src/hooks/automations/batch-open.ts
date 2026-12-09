// Ctrl+B: opens Batch mode on the marked files or on the folder on screen, switching that folder's automations on first when it has none.
import { reportError, setStatus } from "../../components/organisms/bars/status-line";
import { DOWNLOADS_ROOT, inDownloads, inSystem, type TreeNode } from "../../services/ipc/types";
import { listChildren } from "../../services/ipc/api";
import { loadPath } from "../../services/store/virtual";
import { findNode, keyOf, select, selectedNode, selectedNodes, state } from "../../services/store/state";
import { setUserFlag } from "../ops";
import { currentSplit, paneOn } from "../split";
import { autoKinds, batch, batchWorking, openBatchFrom } from "./batch";
import { DOWNLOADS, reviewAbove, reviewScope } from "./scope/review-scope";

// Only these views show one folder's contents, which tells the folder on screen apart from the item picked in it.
const FOLDER_VIEWS = ["grid", "list", "cards", "details"];

const currentView = () => paneOn(currentSplit()?.right ?? false)?.views.current();
const inFolderView = (): boolean => FOLDER_VIEWS.includes(currentView()?.id ?? "");
const warn = (text: string): void => setStatus("warning", text);

function folderOnScreen(): string[] | null {
  const downloads = state.virtual === "downloads" ? [DOWNLOADS_ROOT] : null;
  if (inFolderView()) return currentView()?.openFolder?.()?.relParts ?? downloads;
  const node = (state.selectedKeys.length === 1 ? selectedNodes()[0] : undefined) ?? selectedNode();
  if (!node) return downloads;
  return node.file ? node.relParts.slice(0, -1) : node.relParts;
}

// A plain node keeps no files of its own, so its batch is the one of its review folder.
async function reviewOf(node: TreeNode): Promise<TreeNode | null> {
  if (node.nodeType?.base !== "NODE" || node.flags.includes("data")) return null;
  const children = await listChildren(node.relParts);
  if (children.some((c) => c.file)) return null;
  const review = children.filter((c) => c.nodeType?.base === "REV" && !c.ghost);
  return review.length === 1 ? (review[0] ?? null) : null;
}

// What keeps the folder-flags menu from offering "Activate automations", in words.
function refusal(node: TreeNode): string | null {
  if (node.ghost) return `${node.name} is missing on disk, so Batch mode cannot open on it.`;
  if (node.reserved) return `${node.name} belongs to the app, so Batch mode cannot open on it.`;
  if (node.locked || node.nodeType?.base === "RES") return `${node.name} takes no automations, so Batch mode cannot open on it.`;
  if (node.relParts.length < 2) return `${node.name} is a main folder and takes no automations; open its review folder instead.`;
  if (node.relParts.length > state.depthLimit) return `${node.name} is too deep to switch automations on; activate them in the worknode or node above it.`;
  // An automation set to run by itself before the flag was taken away would start again with it.
  if (autoKinds(node).length > 0) return `${node.name} still has automatic runs set, which would start again; use "Activate automations" in its menu if you want them.`;
  return null;
}

// The batch closes when the selection sits in another review folder, so the selection goes to the batch folder first.
function standIn(folder: string[], review: TreeNode): void {
  if (reviewScope()?.review?.relParts.join("/") === review.relParts.join("/")) return;
  if (inFolderView()) state.showing = keyOf(folder);
  select(folder);
}

async function openOn(folder: string[], files: TreeNode[]): Promise<void> {
  if (inSystem(folder) && !inDownloads(folder)) return warn("Batch mode works in the storage and in Downloads.");
  if (folder.length === 0) return warn("Open a folder first; Batch mode does not work on the storage root.");
  const node = findNode(folder);
  let target = folder;
  let review = inDownloads(folder) ? DOWNLOADS : node && reviewAbove(node);
  let note = "";
  if (!review) {
    if (!node) return warn("This folder is no longer there.");
    const own = files.length === 0 && !node.reserved && !node.ghost ? await reviewOf(node) : null;
    if (own) {
      await loadPath(own.relParts);
      review = findNode(own.relParts);
      target = own.relParts;
      note = `${node.name} keeps its files in ${own.name}, so Batch mode opened there.`;
    } else {
      const why = refusal(node);
      if (why) return warn(why);
      if (!(await setUserFlag(node, true, "autom"))) return;
      const flagged = findNode(folder);
      review = flagged && reviewAbove(flagged);
      note = `Automations are now active in ${node.name}; Batch mode is open.`;
    }
  }
  if (!review || batch) return;
  if (!inDownloads(target)) standIn(target, review);
  await openBatchFrom({ folders: files.length > 0 ? [] : [target], files, label: "", review });
  if (note && batch) setStatus("info", note);
}

let opening = false;

export function openBatchHere(): void {
  if (batch || batchWorking() || opening || state.busy || state.editing) return;
  const nodes = state.selectedKeys.length > 1 ? selectedNodes() : [];
  const files = nodes.filter((n) => n.file);
  const folder = nodes.length > 0 ? files[0]?.relParts.slice(0, -1) : folderOnScreen();
  if (folder === undefined) return warn("Batch mode works on files; select files, or a single folder.");
  if (files.some((f) => keyOf(f.relParts.slice(0, -1)) !== keyOf(folder ?? []))) return warn("The selected files are in different folders; select files of one folder.");
  opening = true;
  openOn(folder ?? [], files)
    .catch((e: unknown) => reportError("error", e, "Batch mode"))
    .finally(() => (opening = false));
}
