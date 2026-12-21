// User operations: call the backend, patch or replace the tree, report errors in the status line.
import { noteDeleted, noteFileMoves, noteFolderMoves, noteNativeMoves } from "./undo";
import * as api from "../services/ipc/api";
import { shareNodeSaved } from "../services/ipc/events";
import { showWarningsAgain } from "../services/store/prefs";
import { choiceDialog, warningConfirmDialog } from "../components/organisms/dialogs/info-dialog/info-dialog";
import { hideScopeDialog } from "../components/organisms/dialogs/info-dialog/hide-scope-dialog";
import { el } from "../components/dom";
import { beginOperationStatus, clearStatus, endOperationStatus, setStatus, reportError } from "../components/organisms/bars/status-line";
import { markRefreshed } from "./auto-refresh";
import { checkStorage } from "./startup-check";
import { runIntake } from "./intake";
import { checkRootFolders } from "./root-check";
import { checkExtraReviews } from "./extra-reviews";
import { checkSupportUpgrade } from "./support-upgrade";
import { confirmPendingSettings } from "./settings-confirm";
import { onScreen, relist, relistSystem, rereadKept, visibleLevels, whileArriving } from "./relist";
import { loadOther, loadOtherVirtual } from "./split";
import { dropNotice, type Notice } from "./drop-summary";
import { applySettings, findNode, followExpanded, hydrate, isVirtualShown, keyOf, lastSelection, leaveVirtual, listed, notify, outermost, patchLevels, pruneSelection, reveal, select, selectedNode, serializeSetting, setBusy, setTree, sortOf, startEdit, state, virtualRoot, type Settings } from "../services/store/state";
import { sortedForColumns } from "../services/store/sort";
import { followReorder } from "../services/store/id-order";
import { loadVirtual, virtualNodes } from "../services/store/virtual";
import { isCancelledListing } from "../services/store/listing";
import { invalidateSizes } from "../services/store/folder-size";
import { saveReviewFilter } from "../services/store/review-list";
import { outputOf, ownersOf, UNKNOWN } from "../services/store/node-info";
import { goToPlace, toggleBoard } from "./virtual-nav";
import { isDelivery, pickInside, todayStamp, type Delivery } from "./outputs";
import { inSystem, isFmError, systemName } from "../services/ipc/types";
import { noFilesMessage, takesFiles } from "../services/store/system-folders";
import { plural } from "../services/plural";
import { localStamp } from "../services/stamp";
import { activeScope } from "../services/store/scope-filter";
import { runScopeFilter } from "./scope-filter";
import type { BoardCard, Copied, EditableType, HiddenChoice, IdTarget, LevelPatch, Mutation, NewKind, Picks, Resolution, TreeNode, TreeSnapshot, WkbStatus } from "../services/ipc/types";

async function reload(snapshot?: TreeSnapshot, full = true, touched?: string[][]): Promise<void> {
  markRefreshed();
  invalidateSizes(touched);
  const tree = snapshot ?? (await api.refresh(full));
  const kept = setTree(tree, onScreen);
  if (tree.warnings.length > 0) setStatus("warning", tree.warnings.join(". "));
  followExpanded();
  await rereadKept(kept);
  await hydrate();
  await loadVirtual();
  const before = state.selectedKey;
  pruneSelection();
  // The sync fallback only sees loaded levels; a path past them is walked again before settling on a parent.
  const after = state.selectedKey;
  if (before !== null && before !== after && (after === null || before.startsWith(`${after}/`))) await reveal(before.split("/"));
  await loadOther();
  await loadOtherVirtual();
  await askAboutCopies(tree.copies);
}

// Shown once the operation succeeds, because callers clear the status line right after a reload.
let unresolvedCopies: string | null = null;
let doneNotice: Notice | null = null;

// The backend marks each copy only once, so a dismissed question leaves the copy marked and is not asked again.
async function askAboutCopies(copies: Copied[]): Promise<void> {
  const dismissed: string[] = [];
  for (const { relParts, original } of copies) {
    const answer = await choiceDialog(
      "Copied folder found",
      `"${relParts.join("/")}" looks like a copy of "${original.join("/")}". Is it a copy, or a new, independent project?`,
      [["copy", "It is a copy"], ["independent", "New project"]],
    );
    if (answer === "copy" || answer === "independent") await api.answerCopy(relParts, answer);
    else dismissed.push(`"${relParts.join("/")}"`);
  }
  if (dismissed.length > 0) unresolvedCopies = `Unresolved copy: ${dismissed.join(", ")} stays marked as a copy of another folder.`;
}

// A level whose parent the UI never loaded cannot be patched, so the tree is read again.
async function patch(levels: LevelPatch[]): Promise<void> {
  const patched = patchLevels(levels, onScreen);
  if (!patched) return reload();
  for (const nodes of patched) await hydrate(nodes);
  await loadVirtual();
  pruneSelection();
}

async function run(fn: () => Promise<void>, progress?: string): Promise<boolean> {
  if (progress) beginOperationStatus(progress);
  setBusy(true);
  try {
    await fn();
    if (doneNotice) {
      setStatus(doneNotice.level, doneNotice.text);
      doneNotice = null;
    }
    if (unresolvedCopies) {
      setStatus("warning", unresolvedCopies);
      unresolvedCopies = null;
    }
    return true;
  } catch (e) {
    // An empty clipboard is a user slip, not a failure.
    reportError(isFmError(e) && e.kind === "clipboardEmpty" ? "warning" : "error", e);
    if (isFmError(e) && (e.kind === "stale" || e.kind === "notFound")) {
      try {
        await reload();
      } catch (reloadError) {
        reportError("error", reloadError);
      }
    }
    return false;
  } finally {
    if (progress) endOperationStatus();
    setBusy(false);
  }
}

const orRoot = (parent: string[]) => (parent.length > 0 ? parent : null);

// A move or copy passes follow=false, so the view stays on the folder the user was in.
export async function applyMutation(raw: Mutation, fallback: string[] | null = null, follow = true): Promise<void> {
  const m = api.visibleMutation(raw);
  const target = follow ? (m.select ?? fallback) : null;
  if (target) {
    for (let i = 1; i < target.length; i++) state.expanded.add(keyOf(target.slice(0, i)));
    select(target);
  }
  if (m.tree === null) await patch(m.levels);
  // The backend may flag a tree change and leave the node list empty; the tree then has to be read again.
  else if (m.tree.nodes.length === 0 && m.tree.yamlChanged) await reload();
  else await reload(m.tree, true, m.levels.length > 0 ? m.levels.map((l) => l.parent) : undefined);
  if (m.warnings.length > 0) setStatus("warning", m.warnings.join(". "));
  else clearStatus();
}

// Only the last snapshot already holds every earlier change; an older one is stale, so an empty flagged tree makes applyMutation read it again.
export function mergeMutations(ms: Mutation[]): Mutation {
  const last = ms[ms.length - 1];
  const stale = last.tree === null && ms.some((m) => m.tree !== null);
  return {
    tree: stale ? { root: "", nodes: [], yamlChanged: true, copies: [], warnings: [] } : last.tree,
    levels: ms.flatMap((m) => m.levels),
    select: last.select,
    warnings: ms.flatMap((m) => m.warnings),
  };
}

// One backend call per item but a single tree update; a failure stops the loop and still applies what succeeded before it.
async function applyEach<T>(items: T[], call: (item: T) => Promise<Mutation>, fallback: string[] | null = null, follow = true): Promise<void> {
  const done: Mutation[] = [];
  let failed = false;
  let error: unknown;
  try {
    for (const item of items) done.push(await call(item));
  } catch (e) {
    failed = true;
    error = e;
  }
  if (done.length > 0) await applyMutation(mergeMutations(done), fallback, follow);
  if (failed) throw error;
}

const mutate = (call: () => Promise<Mutation>, fallback?: string[] | null) => run(async () => applyMutation(await call(), fallback));

// Loading the tree waits for any change the backend is still making, so the status line says the storage is opening instead of showing nothing.
export async function init(): Promise<boolean> {
  let ready = false;
  const ok = await run(async () => {
    if (!(await checkStorage())) return;
    try {
      const saved = await api.getSettings();
      applySettings(saved);
      // The watch is on by default, so a Storage that never chose gets its task once.
      if (saved.watchExternal === undefined && (await changeSetting("watchExternal", true))) await api.syncSchedule(true);
    } catch (e) {
      reportError("warning", e, "Settings");
    }
    try {
      state.systemFound = await api.systemFolders();
    } catch (e) {
      reportError("warning", e, "System folders");
    }
    try {
      const { depthWarning, maxDepth } = await api.getStorage();
      state.depthLimit = maxDepth;
      if (depthWarning) setStatus("warning", depthWarning);
    } catch (e) {
      reportError("warning", e, "Storage info");
    }
    await reload(await api.loadTree());
    ready = true;
    const last = state.settings.onLaunch === "continue" ? lastSelection() : null;
    if (!last) return;
    state.showing = last.shown;
    if (last.key) await reveal(last.key.split("/"));
    if (last.virtual === "board") await toggleBoard();
    else if (last.virtual !== null && isVirtualShown(last.virtual)) await goToPlace(last);
  }, "Opening the storage…");
  if (!ready) await retryLoad();
  else if (state.selectedKey !== null && findNode(state.selectedKey.split("/")) === null) fallBackToRoot();
  if (ok && ready) void checkSupportUpgrade(applySupportUpgrade, finishSupportUpgrade).then(() => checkExtraReviews(mergeExtraReview)).then(confirmPendingSettings);
  if (ok && ready) void reportTaskProblems();
  return ok;
}

// A launch that could not read the tree (a lock, a busy disk) would leave a window with nothing to show, so it tries again a few times.
const LOAD_RETRIES = 3;
const LOAD_RETRY_MS = 2_000;
async function retryLoad(): Promise<void> {
  for (let i = 0; i < LOAD_RETRIES && state.tree === null; i++) {
    await new Promise((resolve) => window.setTimeout(resolve, LOAD_RETRY_MS));
    if (await refresh()) fallBackToRoot();
  }
}

// The place the last session left may be gone; the storage root is always there to show.
function fallBackToRoot(): void {
  leaveVirtual();
  select(null);
  notify();
}

// Scheduled tasks run hidden, so a failed last run is only seen here.
async function reportTaskProblems(): Promise<void> {
  try {
    const problems = await api.scheduledTaskProblems();
    if (problems.length > 0) setStatus("warning", problems.join(". "));
  } catch (e) {
    setStatus("warning", "Could not check the scheduled tasks.", api.describeError(e));
  }
}

const applySupportUpgrade = (relParts: string[]) => run(async () => applyMutation(await api.applySupportUpgrade(relParts)), `Updating "${relParts[relParts.length - 1]}"…`);

// The root folders change shape, so the tree is read again and any leftover the move kept is reported.
const finishSupportUpgrade = () =>
  run(async () => {
    const warnings = await api.finishSupportUpgrade(localStamp());
    await reload();
    if (warnings.length > 0) setStatus("warning", warnings.join(". "));
    else clearStatus();
  }, "Updating the storage root…");

const mergeExtraReview = (relParts: string[]) => run(async () => applyMutation(await api.mergeExtraReview(relParts)), `Merging "${relParts[relParts.length - 1]}"…`);

export const changeSetting = <K extends keyof Settings>(key: K, value: Settings[K]) =>
  run(async () => {
    await api.setSetting(key, serializeSetting(value));
    state.settings[key] = value;
    // An entry hidden while it is open would leave its list on screen, so the view goes back to the root.
    if (state.virtual !== null && !isVirtualShown(state.virtual)) {
      leaveVirtual();
      select(null);
    }
    notify();
  });

// The tree is read again at once, as the depth decides what it holds.
export const changeTreeDepth = (depth: number) =>
  run(async () => {
    await api.setSetting("treeDepth", String(depth));
    state.depthLimit = depth;
    await reload();
    clearStatus();
  });

export const resetPreferences = () =>
  run(async () => {
    const wasLogging = state.settings.debugLogging;
    await api.resetSettings();
    showWarningsAgain();
    applySettings({});
    if (wasLogging) await api.stopDebugLog();
    await reload();
    notify();
  });

export const restoreBackupNamed = (name: string, stamp: string) =>
  run(async () => {
    await api.restoreBackup(name, stamp);
    applySettings(await api.getSettings());
    await reload();
    clearStatus();
  });

// Automatic callers pass full=false so only the manual refresh rebuilds the indexes.
export async function refresh(full = true): Promise<boolean> {
  if (state.busy) return false;
  const ok = await run(async () => {
    await reload(undefined, full);
    if (activeScope() !== null) void runScopeFilter();
    clearStatus();
  });
  if (ok) void checkRootFolders(resolveInvalid, deleteInvalid, full);
  return ok;
}

const BUSY_RETRY_MS = 1_000;

// Folders the backend has no say over are listed from disk; the intake checks only run when one actually appeared.
export async function relistLevels(folders: string[][] | null): Promise<void> {
  if (state.busy) {
    // A watcher batch may carry another process's change, which nothing else would bring in, so it waits for the operation.
    if (folders !== null) window.setTimeout(() => void relistLevels(folders), BUSY_RETRY_MS);
    return;
  }
  try {
    const added = await relist(folders ?? visibleLevels(), folders !== null);
    const shownRoot = virtualRoot(state.virtual);
    if (folders === null && shownRoot !== null) await relistSystem(shownRoot);
    if (activeScope() !== null) void runScopeFilter();
    if (state.virtual === "search") {
      await loadVirtual();
      notify();
    }
    if (added && folders !== null) {
      void runIntake(reload);
      void checkRootFolders(resolveInvalid, deleteInvalid);
    }
  } catch (e) {
    reportError("warning", e, "Refresh");
  }
}

export async function expand(node: TreeNode): Promise<void> {
  const key = keyOf(node.relParts);
  state.expanded.add(key);
  notify();
  try {
    await hydrate();
  } catch (e) {
    // A tab left mid-load keeps the folder open, so it reads again when the tab comes back.
    if (isCancelledListing(e)) return;
    state.expanded.delete(key);
    reportError("error", e);
  }
  notify();
}

export async function toggleExpand(node: TreeNode): Promise<void> {
  const key = keyOf(node.relParts);
  if (!node.hasChildren) return;
  if (state.expanded.has(key)) {
    state.expanded.delete(key);
    notify();
    return;
  }
  await expand(node);
}

export const addNext = async (node: TreeNode, kind: NewKind) => {
  const atRoot = node.relParts.length === 1;
  if (atRoot) {
    if (kind === "worknode") return;
    const confirmed = await warningConfirmDialog(
      "You are about to create a main category!",
      [
        el("p", {},
          "Choose a broad, stable name because Level 1 categories should not be renamed later; linked paths and shortcuts may depend on them. ",
          el("a", { href: "https://ant-system.vercel.app/en/foundationals/folder-structure#level-1", target: "_blank", rel: "noopener noreferrer" }, "Learn more"),
        ),
        "If you proceed, keep more specific folders inside this category.",
      ],
      "Create category",
    );
    if (!confirmed) return;
  }
  const parentName = node.relParts.length > 1 ? node.relParts[node.relParts.length - 2] : "Storage root";
  const progress = atRoot
    ? "Creating a main category in Storage root…"
    : `Creating ${kind === "worknode" ? "worknode" : "node"} in "${parentName}"…`;
  await run(async () => applyMutation(await api.addNode(node.relParts, kind)), progress);
};

export const addChild = (node: TreeNode, kind: NewKind) =>
  run(
    async () => applyMutation(await api.addChild(node.relParts, kind)),
    `Creating ${kind === "worknode" ? "worknode" : "node"} in "${node.name}"…`,
  );

export const addPlainFolder = (node: TreeNode) =>
  run(async () => {
    const m = await api.addPlainFolder(node.relParts);
    await applyMutation(m);
    if (m.select) startEdit(m.select);
  }, `Creating a folder in "${node.name}"…`);

export const reorderChildren = (folder: TreeNode, targets: IdTarget[], renames: Map<string, string>) =>
  run(async () => {
    const m = await api.reorderIds(folder.relParts, targets);
    followReorder(folder.relParts, renames);
    await applyMutation(m);
  }, `Reordering ids in "${folder.name}"…`);

// A refused name reopens the editor with the typed text and the reason, so the user fixes it in place.
export async function renameTo(node: TreeNode, editable: string, view?: Element | null): Promise<boolean> {
  const text = editable.trim();
  if (text === node.editableName || node.file || inSystem(node.relParts)) return renameRun(node, text);
  setBusy(true);
  let m: Mutation;
  try {
    m = await api.renameNode(node.relParts, text);
  } catch (e) {
    if (!isFmError(e) || e.kind !== "invalidName") return run(() => Promise.reject(e));
    state.editing = { key: keyOf(node.relParts), draft: editable, focused: false, view, error: api.describeError(e) };
    notify();
    return false;
  } finally {
    setBusy(false);
  }
  return run(() => applyMutation(m));
}

const renameRun = (node: TreeNode, text: string) =>
  run(async () => {
    if (text === node.editableName) return;
    // A native folder is not the storage: the rename happens on disk and its watcher brings the new name in.
    if (inSystem(node.relParts)) {
      await api.renameDownload(node.relParts, text);
      await relistSystem(node.relParts[0]);
      return;
    }
    await applyMutation(node.file ? await api.renameFile(node.relParts, text) : await api.renameNode(node.relParts, text));
  });

export async function setType(node: TreeNode, base: EditableType, status: WkbStatus): Promise<void> {
  const ok = await run(async () => {
    const changed =
      node.actions.changeType && (base !== node.nodeType?.base || (base === "WKB" && status !== node.status));
    if (!changed) return;
    await applyMutation(await api.setNodeType(node.relParts, base, base === "WKB" ? status : null), node.relParts);
  });
  // A worknode with a name outside the track format is announced now, since the check only runs on refresh.
  if (ok && base === "WKB") void checkRootFolders(resolveInvalid, deleteInvalid);
}

// The nearest folder that stays listed takes the selection, so the columns do not close.
// The scope question comes first; cancelling it changes nothing.
export async function hideNode(node: TreeNode): Promise<boolean> {
  const recursive = await hideScopeDialog(true, node.name);
  if (recursive === null) return false;
  return run(async () => {
    const parent = node.relParts.slice(0, -1);
    const sibling = nearestSibling(node);
    const m = await api.setNodeHidden(node.relParts, true, recursive);
    await applyMutation({ ...m, select: sibling ?? orRoot(parent) }, orRoot(parent));
  });
}

// The marked items all leave the view, so the selection falls back to the first one's parent.
export async function hideMany(nodes: TreeNode[]): Promise<boolean> {
  const recursive = await hideScopeDialog(true, plural(nodes.length, "folder"));
  if (recursive === null) return false;
  return run(async () => {
    const parent = nodes[0]?.relParts.slice(0, -1) ?? [];
    await applyEach(nodes, async (node) => ({ ...(await api.setNodeHidden(node.relParts, true, recursive)), select: orRoot(parent) }), orRoot(parent));
  });
}

// The side panel lists the folder's children with a checkbox each, and every checkbox applies at once.
export async function manageHidden(parent: string[]): Promise<void> {
  state.managing = parent;
  state.hiddenChoices = [];
  notify();
  await refreshHiddenChoices();
}

export function stopManaging(): void {
  state.managing = null;
  state.hiddenChoices = [];
  notify();
}

async function refreshHiddenChoices(): Promise<void> {
  const parent = state.managing;
  if (!parent) return;
  await run(async () => {
    const choices: HiddenChoice[] = await api.listHiddenChoices(parent);
    if (state.managing !== parent) return;
    state.hiddenChoices = choices;
    notify();
  });
}

// The row already shows the new state, so the list is not rebuilt; the choice is updated to match.
export async function setChildHidden(name: string, on: boolean): Promise<boolean> {
  const parent = state.managing;
  if (!parent) return false;
  const recursive = await hideScopeDialog(on, name);
  if (recursive === null) return false;
  const saved = await run(async () => applyMutation(await api.setNodeHidden([...parent, name], on, recursive), null, false));
  if (saved) {
    const choice = state.hiddenChoices.find((c) => c.node.name === name);
    if (choice) choice.hidden = on;
  }
  return saved;
}

// An open Properties window keeps its own copy of the node, so it is told when the node's info changes here.
async function announced(relParts: string[], saved: Promise<boolean>): Promise<boolean> {
  if (!(await saved)) return false;
  shareNodeSaved(relParts).catch((e) => reportError("warning", e, "Properties window update"));
  return true;
}

export const setOutput = (node: TreeNode, output: string | null) => announced(node.relParts, mutate(() => api.setNodeOutput(node.relParts, output), node.relParts));

export const setTags = (node: TreeNode, tags: string[]) => announced(node.relParts, mutate(() => api.setNodeTags(node.relParts, tags), node.relParts));

// Finishing a worknode delivers its output, asking first when none is set (where nothing is a valid answer); reopening it brings the delivery back.
export async function setDetails(node: TreeNode, status: WkbStatus | null, owner: string | null): Promise<boolean> {
  const current = findNode(node.relParts) ?? node;
  const finishing = status === "done" && current.status !== "done";
  const reopening = status !== null && status !== "done" && current.status === "done";
  let delivery: Delivery | null = null;
  if (finishing && outputOf(current) === null) {
    const parent = current.relParts.at(-2) ?? "this level";
    const choice = await choiceDialog("Select an Output File", el("p", { class: "dialog-text" }, "It looks like ", el("strong", {}, "no output"), " was set before.\nPlease ", el("strong", {}, "select the project's final file"), ` to keep it in the Outcomes of ${parent}.`), [
      ["none", "Do nothing", "danger-soft"],
      ["all", "Move all project"],
      ["folder", "Choose a folder"],
      ["file", "Choose a file"],
    ]);
    if (!isDelivery(choice)) return false;
    delivery = choice;
  }
  if (delivery === "file" || delivery === "folder") {
    const picked = await pickInside(current, delivery === "folder");
    if (!picked) return false;
    if (picked.relative === null) {
      setStatus("warning", "Pick a file or folder inside the worknode");
      return false;
    }
    if (!(await setOutput(current, picked.relative))) return false;
  }
  const saved = await announced(current.relParts, mutate(() => api.setNodeDetails(current.relParts, status, owner), current.relParts));
  if (!saved) return false;
  if (finishing && delivery !== "none") await announced(current.relParts, mutate(() => api.deliverOutput(current.relParts, todayStamp(), delivery === "all"), current.relParts));
  else if (reopening) await announced(current.relParts, mutate(() => api.restoreOutput(current.relParts), current.relParts));
  return true;
}

export const setFavorite = (node: TreeNode, on: boolean) => mutate(() => api.setFavorite(node.relParts, on), node.relParts);

export const setFavorites = (nodes: TreeNode[], on: boolean) => run(() => applyEach(nodes.filter((n) => n.favorite !== on), (node) => api.setFavorite(node.relParts, on), null, false));

// Each worknode goes through the single-item path, so finishing one still asks for its output.
export async function setManyDetails(nodes: TreeNode[], status: WkbStatus | null, owner: string | null): Promise<void> {
  for (const node of nodes) if (!(await setDetails(node, status, owner))) return;
}

// Each worknode keeps its own owners, so one owner is added to or taken from them without touching the rest.
export async function setOwners(nodes: TreeNode[], next: (owners: string[]) => string[]): Promise<void> {
  for (const node of nodes) {
    const owners = next(ownersOf(node));
    if (owners.join(", ") !== ownersOf(node).join(", ") && !(await setDetails(node, null, owners.join(", ") || UNKNOWN))) return;
  }
}

// Several marked worknodes are flagged in one go; a lone one is also selected, like a favorite.
export const setImportant = (nodes: TreeNode[], on: boolean) =>
  run(async () => {
    const marked = nodes.filter((n) => n.important !== on);
    await applyEach(marked, (node) => api.setImportant(node.relParts, on), marked[0]?.relParts ?? null, nodes.length === 1);
  });

// Placing cards never moves the selection, so the board keeps the card the user is on.
export const placeOnBoard = (cards: BoardCard[]) => mutate(() => api.setBoard(cards));

export const setLinkHidden = (node: TreeNode, on: boolean) => mutate(() => api.setLinkHidden(node.relParts, on), node.relParts);

export function setReviewFilter(hidden: string[], favorites: boolean): void {
  const listing = () => virtualNodes().map((n) => keyOf(n.relParts));
  const before = listing();
  const selected = state.selectedKey;
  saveReviewFilter({ hidden, favorites });
  const remaining = new Set(listing());
  if (selected === null || remaining.has(selected)) return notify();
  // A hidden selection moves to the nearest folder still listed, or to the entry when none is left.
  const index = before.indexOf(selected);
  const nearest = before.slice(index + 1).find((k) => remaining.has(k)) ?? before.slice(0, Math.max(index, 0)).reverse().find((k) => remaining.has(k));
  select(nearest ? nearest.split("/") : null);
}

export const setUserFlag = (node: TreeNode, on: boolean, flag: "data" | "autom" = "data") => mutate(() => api.setUserFlag(node.relParts, on, flag), node.relParts);

export const setReviewAutomation = (node: TreeNode, automation: keyof Picks, on: boolean) => mutate(() => api.setReviewAutomation(node.relParts, automation, on), node.relParts);

// What comes in from outside may break the storage's rules, so the refresh checks run right after it lands, keeping the drop notice.
async function revalidate(): Promise<void> {
  const ok = await run(reload);
  if (!ok) return;
  void runIntake(reload);
  void checkRootFolders(resolveInvalid, deleteInvalid);
}

const refusedAsNative = (target: string[]): boolean => {
  if (takesFiles(target)) return false;
  setStatus("warning", noFilesMessage(target));
  return true;
};

export const dropFiles = async (target: string[], paths: string[]): Promise<void> => {
  if (refusedAsNative(target)) return;
  const ok = await run(
    async () => {
      const { mutation, placed, conflicts } = await whileArriving(target, api.dropFiles(target, paths));
      await applyMutation(mutation);
      doneNotice = dropNotice(placed, mutation.warnings);
      // Each worknode already in the storage gets its own question; only the ones answered "Replace" come back.
      const replace: string[] = [];
      for (const conflict of conflicts) {
        const location = el("a", { href: "#" }, conflict.existing.join("/"));
        location.addEventListener("click", (ev) => {
          ev.preventDefault();
          void api.openNode(conflict.existing).catch((e) => reportError("warning", e));
        });
        // Replacing lands the new one where it was dropped, which is a new path unless that is the folder it already holds.
        const newPath = conflict.existing.slice(0, -1).join("/") !== target.join("/");
        const confirmed = await warningConfirmDialog(
          "Worknode already exists",
          [
            el("p", {}, `"${conflict.name}" is already in the storage at "`, location, `".`),
            el("p", {}, "If you replace it, you send that one (current in your Storage) to the Recycle Bin.", newPath ? " It will also end up at a new path." : ""),
            el("p", {}, "Make sure the new one is a recent version and the old one has no files you could lose."),
          ],
          "Replace",
          "danger",
        );
        if (confirmed) replace.push(conflict.source);
      }
      if (replace.length > 0) {
        const swapped = await api.dropFiles(target, replace, replace);
        await applyMutation(swapped.mutation);
        doneNotice = dropNotice([...placed, ...swapped.placed], swapped.mutation.warnings);
      }
    },
    `Placing ${plural(paths.length, "file")} in "${target[target.length - 1]}"…`,
  );
  if (ok) await revalidate();
};

// The folder's own listing and the open level below it are both read again, since the level may not be among the expanded keys.
async function relistNative(folder: string[]): Promise<void> {
  await relistSystem(folder[0]);
  if (folder.length > 1) await relist([folder], true);
}

const pasteIntoNative = (target: string[]) =>
  run(async () => {
    await api.pasteIntoDownloads(target);
    await relistNative(target);
  }, "Pasting files…");

// A native folder is not the storage, so refreshing it reads only the disk.
export const refreshNative = (folder: string[]) => run(() => relistNative(folder));

// Items of the storage or a native folder go into a native one; what another app drops arrives as paths and is copied.
export async function placeInNative(target: string[], sources: string[][], paths: string[], copy: boolean): Promise<void> {
  const nodes = sources.map((parts) => findNode(parts));
  const tracked = copy ? [] : nodes.filter((n): n is TreeNode => n !== null && !n.file && n.inYaml);
  // Outside the storage a folder keeps no status, tags or owner, and Ctrl+Z cannot bring those back.
  if (tracked.length > 0 && !(await warningConfirmDialog("Move out of the storage?", [`${tracked.map((n) => `"${n.name}"`).join(", ")} will leave the storage for ${systemName(target)}, and its details in the storage are removed. Ctrl+Z cannot undo this.`], "Move", "danger"))) return;
  const count = plural(sources.length + paths.length, "item");
  const copied = copy || paths.length > 0;
  await run(async () => {
    const { placed, failures } = await api.placeInNative(target, sources, paths, copy);
    if (!copied) {
      noteNativeMoves(placed.flatMap((p) => {
        const n = nodes[p.source];
        return n && tracked.includes(n) ? [] : [{ now: [...target, p.name], path: p.path, parent: (sources[p.source] ?? []).slice(0, -1) }];
      }));
    }
    const left = copied ? [] : sources.map((parts) => parts.slice(0, -1));
    await relist([...new Map([target, ...left].map((parts) => [keyOf(parts), parts])).values()], true);
    doneNotice = failures.length > 0 ? { level: "warning", text: failures.join(". ") } : { level: "info", text: `${copied ? "Copied" : "Moved"} ${plural(placed.length, "item")} to ${target.length > 1 ? target[target.length - 1] : systemName(target)}.` };
  }, `${copied ? "Copying" : "Moving"} ${count} to ${systemName(target)}…`);
  if (tracked.length === 0) return;
  await refresh();
  await forgetMoved(tracked.map((n) => n.relParts));
}

// The new folder is named by the user right away, so the edit starts once the operation lets go of the busy flag.
export async function newNativeFolder(parent: string[]): Promise<void> {
  let made = "";
  const ok = await run(async () => {
    made = await api.createDownloadFolder(parent, "New folder");
    await relistNative(parent);
  }, "Creating a folder…");
  if (ok) startEdit([...parent, made]);
}

export const pasteFiles = async (target: string[]): Promise<void> => {
  if (inSystem(target)) {
    await pasteIntoNative(target);
    return;
  }
  if (refusedAsNative(target)) return;
  const ok = await run(
    async () => {
      const { mutation, placed } = await whileArriving(target, api.pasteFiles(target));
      await applyMutation(mutation);
      doneNotice = dropNotice(placed, mutation.warnings);
    },
    `Pasting files in "${target[target.length - 1]}"…`,
  );
  if (ok) await revalidate();
};

// Files already in the storage move (or copy) into a folder, with the same placement as files dropped from Explorer.
export const moveFiles = (sources: string[][], target: string[], copy: boolean) =>
  run(
    async () => {
      if (!copy) selectionAfterMoving(sources);
      const { mutation, placed } = await whileArriving(target, api.moveFilesIn(sources, target, copy));
      await applyMutation(mutation);
      if (!copy) noteFileMoves(sources, placed);
      doneNotice = dropNotice(placed, mutation.warnings);
    },
    `${copy ? "Copying" : "Moving"} files to "${target[target.length - 1]}"…`,
  ).then(async (ok) => { if (ok) await revalidate(); });

// A folder moved out of the storage on purpose loses its record, instead of staying listed as missing.
export const forgetMoved = (sources: string[][]) =>
  // The tree is no longer updated between deletes, so a ghost inside another one is left to its ancestor's delete.
  run(() => applyEach(outermost(sources.filter((parts) => findNode(parts)?.ghost)), (parts) => api.deleteNode(parts, true, false), null, false));

// Folders move one at a time, each on its own mutation; a failed one is reported without stopping the rest.
export const moveFolders = (sources: string[][], destination: string[], copy: boolean) =>
  run(
    async () => {
      if (!copy) selectionAfterMoving(sources);
      const done: Mutation[] = [];
      const failures: string[] = [];
      const moved: { now: string[]; parent: string[]; name: string }[] = [];
      for (const source of sources) {
        try {
          const m = await api.moveFolder(source, destination, copy);
          done.push(m);
          // A folder that lands past the depth limit selects its destination, so its new name is unknown and the move is not undoable.
          if (!copy && m.select && keyOf(m.select) !== keyOf(destination)) moved.push({ now: m.select, parent: source.slice(0, -1), name: source.at(-1) ?? "" });
        } catch (e) {
          failures.push(api.describeError(e));
        }
      }
      noteFolderMoves(moved);
      if (done.length > 0) await applyMutation(mergeMutations(done), null, false);
      if (failures.length > 0) setStatus("error", failures.join(". "));
    },
    `${copy ? "Copying" : "Moving"} ${sources.length === 1 ? `"${sources[0][sources[0].length - 1]}"` : `${sources.length} folders`} to "${destination[destination.length - 1]}"…`,
  ).then(async (ok) => { if (ok) await revalidate(); });

export const resolveInvalid = (relParts: string[], resolution: Resolution) =>
  run(
    async () => applyMutation(await api.resolveInvalid(relParts, resolution)),
    `Fixing "${relParts[relParts.length - 1]}"…`,
  );

function deleteFolderLine(name: string, { files, dirs }: { files: number; dirs: number }): string {
  const inside = [files > 0 ? plural(files, "file") : "", dirs > 0 ? plural(dirs, "folder") : ""].filter(Boolean).join(" and ");
  return inside ? `"${name}" is deleted with the ${inside} inside` : `"${name}" is deleted`;
}

// The invalid folder may not be in the loaded tree, so the backend inspects it and the dialog asks like a tree delete does.
export async function deleteInvalid(relParts: string[]): Promise<boolean> {
  const name = relParts[relParts.length - 1] ?? "";
  let deleted = false;
  const ok = await run(async () => {
    const preview = await api.inspectDelete(relParts);
    const nonEmpty = preview.files + preview.dirs > 0;
    if (state.settings.confirmDelete && !preview.ghost) {
      if (!(await warningConfirmDialog("Delete folder", [deleteFolderLine(name, preview)], "Delete", "danger"))) return;
    }
    beginOperationStatus(`Deleting "${name}"…`);
    await applyMutation(await api.deleteNode(relParts, preview.ghost, nonEmpty));
    deleted = true;
  }, "Waiting for user decision…");
  return ok && deleted;
}

// The folder after it in its column as the user sees it, else the one before; null when it is the only one shown.
// The folder after it in its column as the user sees it, else the one before; items that are leaving are skipped.
function nearestSibling(node: TreeNode, leaving: string[][] = []): string[] | null {
  const parent = node.relParts.slice(0, -1);
  const level = parent.length > 0 ? (findNode(parent)?.children ?? []) : (state.tree?.nodes ?? []);
  const shown = sortedForColumns(listed(level), sortOf(keyOf(parent)), state.settings.pinFavorites);
  const at = shown.findIndex((n) => n.name === node.name);
  if (at < 0) return null;
  const gone = new Set(leaving.map(keyOf));
  for (let distance = 1; distance < shown.length; distance++) {
    const after = shown[at + distance];
    const before = shown[at - distance];
    if (after && !gone.has(keyOf(after.relParts))) return after.relParts;
    if (before && !gone.has(keyOf(before.relParts))) return before.relParts;
  }
  return null;
}

// A moved selection leaves nothing selected, so the nearest item that stays takes it and the columns stay open.
function selectionAfterMoving(moving: string[][]): void {
  const key = state.selectedKey;
  if (key === null || !moving.some((parts) => keyOf(parts) === key)) return;
  const node = selectedNode();
  if (!node) return;
  const sibling = nearestSibling(node, moving);
  const parent = node.relParts.slice(0, -1);
  select(sibling ?? orRoot(parent));
}

// Files have no contents to count, so they only need the confirmation and the sibling choice.
async function removeFile(node: TreeNode): Promise<void> {
  if (state.settings.confirmDelete && !(await warningConfirmDialog("Delete file", [`"${node.name}" is deleted`, UNDO_HINT], "Delete", "danger"))) return;
  beginOperationStatus(`Deleting "${node.name}"…`);
  const sibling = nearestSibling(node);
  await applyMutation(await tracked([node.relParts], () => api.deleteFile(node.relParts)), sibling ?? node.relParts.slice(0, -1));
}

export const remove =(node: TreeNode) =>
  run(async () => {
    if (node.file) return removeFile(node);
    const preview = await api.inspectDelete(node.relParts);
    const nonEmpty = preview.files + preview.dirs > 0;
    if (state.settings.confirmDelete && !preview.ghost) {
      if (!(await warningConfirmDialog("Delete folder", [deleteFolderLine(node.name, preview)], "Delete", "danger"))) return;
    }
    beginOperationStatus(`Deleting "${node.name}"…`);
    const sibling = nearestSibling(node);
    const m = await tracked([node.relParts], () => api.deleteNode(node.relParts, preview.ghost, nonEmpty));
    const parent = node.relParts.slice(0, -1);
    await applyMutation(m, sibling ?? orRoot(parent));
  }, "Waiting for user decision…");

export const removeDownloads = (nodes: TreeNode[]) =>
  run(async () => {
    const what = nodes.length === 1 ? `"${nodes[0]?.name ?? ""}" goes` : `${plural(nodes.length, "item")} go`;
    if (state.settings.confirmDelete && !(await warningConfirmDialog("Delete", [`${what} to the Recycle Bin`], "Delete", "danger"))) return;
    beginOperationStatus(`Deleting ${plural(nodes.length, "item")}…`);
    await tracked(nodes.map((n) => n.relParts), () => api.deleteDownloads(nodes.map((n) => n.relParts)));
    await relistSystem();
  }, "Waiting for user decision…");

const CANCELLED = "cancelled by the user";
const UNDO_HINT = "Changed your mind? Ctrl+Z puts it back for 2 hours, or until the app closes.";

// The transfer window follows a deletion from its first item to its last, however many calls it takes.
async function tracked<T>(targets: string[][], work: () => Promise<T>): Promise<T> {
  const job = await api.beginDelete(targets).catch((e: unknown) => {
    reportError("warning", e, "Transfer progress");
    return null;
  });
  try {
    const done = await work();
    if (!targets.some(inSystem)) noteDeleted(targets.length);
    return done;
  } finally {
    if (job !== null) await api.endDelete(job).catch((e: unknown) => reportError("warning", e, "Transfer progress"));
  }
}

// One confirmation for the batch; each item is then deleted on its own, so one refusal does not stop the rest.
export const removeMany = (nodes: TreeNode[]) =>
  run(async () => {
    const keep = new Set(outermost(nodes.map((n) => n.relParts)));
    const picked = nodes.filter((n) => keep.has(n.relParts));
    if (state.settings.confirmDelete && !(await warningConfirmDialog("Delete items", [`${picked.length} items are deleted. Folders go with their contents.`, UNDO_HINT], "Delete", "danger"))) return;
    beginOperationStatus(`Deleting ${picked.length} items…`);
    const failures: string[] = [];
    await tracked(picked.map((n) => n.relParts), async () => {
      for (const node of picked) {
        try {
          if (node.file) {
            await applyMutation(await api.deleteFile(node.relParts));
          } else {
            const preview = await api.inspectDelete(node.relParts);
            await applyMutation(await api.deleteNode(node.relParts, preview.ghost, preview.files + preview.dirs > 0));
          }
        } catch (e) {
          const why = api.describeError(e);
          // Cancel in the transfer window stops the batch; the rest stay where they are.
          if (why.includes(CANCELLED)) break;
          failures.push(why);
        }
      }
    });
    if (failures.length > 0) setStatus("error", failures.join(". "));
  }, "Waiting for user decision…");