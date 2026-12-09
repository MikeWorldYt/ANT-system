// Batch mode: the dry run of a review folder's automations takes the place of the views until it is run or left.
import * as api from "../../services/ipc/api";
import { hush } from "../file-trips";
import { refresh, setReviewAutomation } from "../ops";
import { noteSorted } from "../undo";
import { plural } from "../../services/plural";
import { findNode, notify, select, state } from "../../services/store/state";
import { openVirtual } from "../virtual-nav";
import { currentSplit } from "../split";
import { loadPath } from "../../services/store/virtual";
import { readPref, savePref } from "../../services/store/prefs";
import { onDownloadsChanged, onStorageChanged } from "../../services/ipc/events";
import { inDownloads, inSystem } from "../../services/ipc/types";
import { DOWNLOADS } from "./scope/review-scope";
import { skipReplay, snapshotView, startReplay } from "./batch-replay";
import { applyAssignments, followAssignments, freeNames, type Assignments } from "./batch-assign";
import { applyOverrides, type Overrides, type ProjectOverride } from "./batch-overrides";
import { reportError, setStatus } from "../../components/organisms/bars/status-line";
import type { Picks, PlannedFile, TreeNode } from "../../services/ipc/types";
import type { ReviewScope } from "./scope/review-scope";

// A file renamed by hand inside the batch, with the dates it had, to know it again.
export interface Renamed {
  from: string;
  to: string;
  stamps?: TreeNode["stamps"];
}

interface Batch {
  review: TreeNode;
  folder: string[];
  only: string[];
  rows: PlannedFile[];
  picks: Picks;
  // Files left unticked, kept by name so a new dry run does not tick them again.
  skipped: Set<string>;
  overrides: Overrides;
  assigned: Assignments;
  // Subfolders the batch folder already has, so the view tells a folder the run fills from one it creates.
  dirs: Set<string>;
  // The split pane the batch took, so the other pane stays free to browse and drag from.
  right: boolean;
  // The folder's files as listed, by name, for the dates and sizes the Details view shows.
  files: Map<string, TreeNode>;
  // Quick renames Ctrl+Z can take back, one entry per action; never saved.
  renames: Renamed[][];
  // The view the batch replaced when it opened, and whether it now waits in another tab rather than being closed.
  viewBefore?: string;
  parked?: boolean;
  // Set while its run works, then whether the files moved; a refused run opens it again.
  run?: "working" | "done";
}

export let batch: Batch | null = null;
// Closed on screen while its run works; its tab still holds it, in case the run is refused.
let running: Batch | null = null;
export const batchWorking = (): boolean => running !== null;

// Files keep landing while the dry run is open, from a download or another app, so the folder is read again when the watcher reports it and replanned when its files change.
const WATCH_DEBOUNCE_MS = 400;
// The storage watcher never sees the native folders and only Downloads has a watcher of its own, so the rest are read on a slow timer.
const NATIVE_POLL_MS = 5000;
let poll = 0;
let debounce = 0;
let unlisten: (() => void)[] = [];
// Bumped on every stop, so a subscription that resolves after its batch closed unsubscribes at once.
let session = 0;
let seen = "";

const fileList = async (folder: string[]): Promise<string> =>
  (await api.listChildren(folder)).filter((c) => c.file).map((c) => c.name).sort().join("\n");

function stopWatch(): void {
  session++;
  window.clearInterval(poll);
  window.clearTimeout(debounce);
  poll = 0;
  debounce = 0;
  for (const off of unlisten) off();
  unlisten = [];
}

// A change in an ancestor folder can move or remove the batch folder, so it counts too.
const touches = (folder: string[], changed: string[][]): boolean => changed.some((c) => c.length <= folder.length && c.every((part, i) => part === folder[i]));

async function recheck(): Promise<void> {
  if (!batch) return;
  if (state.busy) return schedule();
  try {
    const list = await fileList(batch.folder);
    if (list === seen || !batch) return;
    seen = list;
    await replanBatch(batch.picks);
  } catch (e) {
    console.warn("Batch watch could not read the folder", e);
  }
}

// One bursty download fires many events, so they collapse into a single read.
function schedule(): void {
  window.clearTimeout(debounce);
  debounce = window.setTimeout(() => {
    debounce = 0;
    void recheck();
  }, WATCH_DEBOUNCE_MS);
}

function startWatch(folder: string[]): void {
  stopWatch();
  const mine = session;
  void fileList(folder).then((list) => (seen = list), (e: unknown) => console.warn("Batch watch could not read the folder", e));
  const keep = (sub: Promise<() => void>): void => {
    sub.then(
      (off) => {
        if (mine === session) unlisten.push(off);
        else off();
      },
      (e: unknown) => console.warn("Batch watch could not subscribe", e),
    );
  };
  if (inDownloads(folder)) keep(onDownloadsChanged((root) => root === folder[0] && schedule()));
  else if (inSystem(folder)) poll = window.setInterval(() => void recheck(), NATIVE_POLL_MS);
  else keep(onStorageChanged((e) => (e.rescan || touches(folder, e.folders)) && schedule()));
}

// An open dry run is kept across restarts: it changes nothing until it runs, so reopening it only saves the user its setup.
const SAVED = "fm.batch";

interface SavedBatch {
  root: string;
  review: string[];
  folder: string[];
  only: string[];
  picks: Picks;
  skipped: string[];
  // Missing in a batch saved by an older version.
  overrides?: Overrides;
  assigned?: [string, string | null][];
}

function remember(): void {
  const saved: SavedBatch | null = batch && state.tree ? { root: state.tree.root, review: batch.review.relParts, folder: batch.folder, only: batch.only, picks: batch.picks, skipped: [...batch.skipped], overrides: batch.overrides, assigned: [...batch.assigned] } : null;
  savePref(SAVED, saved ? JSON.stringify(saved) : "");
}

// The views the batch can be drawn in; the others fall back to List.
export const BATCH_VIEWS = ["list", "grid", "cards", "details"];

export const changes = (row: PlannedFile): boolean => row.name !== row.file || row.project !== null || row.folder !== null;

// A file the sort is unsure of starts unticked.
export const isTicked = (row: PlannedFile): boolean => changes(row) && !batch?.skipped.has(row.file);

export function setTicked(row: PlannedFile, on: boolean): void {
  if (!batch) return;
  if (on) batch.skipped.delete(row.file);
  else batch.skipped.add(row.file);
  remember();
}

async function load(picks: Picks): Promise<void> {
  if (!batch) return;
  batch.picks = picks;
  const before = new Set(batch.rows.map((r) => r.file));
  const open = batch;
  const [rows, children] = await Promise.all([api.planAutomations(open.folder, open.only, picks), api.listChildren(open.folder)]);
  // A run or a close may have ended this batch while its dry run was being read.
  if (batch !== open) return;
  const there = new Set(children.map((c) => c.name));
  batch.assigned = new Map([...batch.assigned].filter(([file]) => there.has(file)));
  applyAssignments(rows, batch.assigned);
  applyOverrides(rows, batch.overrides);
  freeNames(rows, batch.assigned, children);
  batch.rows = rows;
  batch.dirs = new Set(children.filter((c) => !c.file).map((c) => c.name.toLowerCase()));
  batch.files = new Map(children.filter((c) => c.file).map((c) => [c.name, c]));
  for (const row of batch.rows) if (row.project !== null && !row.sure && !before.has(row.file)) batch.skipped.add(row.file);
  remember();
  notify();
}

// A restored run brings back the files it was narrowed to and the ones left unticked, and fails quietly when its folder is gone.
export async function openBatch(scope: ReviewScope, picks: Picks, restored?: Pick<SavedBatch, "only" | "skipped" | "overrides" | "assigned">): Promise<void> {
  const folder = scope.folders[0] ?? scope.files[0]?.relParts.slice(0, -1);
  if (!scope.review || !folder) return;
  batch = { review: scope.review, folder, only: restored?.only ?? scope.files.map((f) => f.name), rows: [], picks, skipped: new Set(restored?.skipped), overrides: restored?.overrides ?? {}, assigned: new Map(restored?.assigned), dirs: new Set(), right: currentSplit()?.right ?? false, files: new Map(), renames: [] };
  try {
    await load(picks);
    startWatch(folder);
  } catch (e) {
    batch = null;
    remember();
    if (restored) console.warn("The saved batch could not reopen", e);
    else reportError("error", e);
    notify();
  }
}

// A batch belongs to the tab it was opened in: leaving the tab parks it, coming back brings it back replanned.
export type ParkedBatch = Batch;

export function parkBatch(): ParkedBatch | null {
  const parked = batch ?? running;
  if (!parked) return null;
  if (parked === running) running = null;
  stopWatch();
  parked.parked = true;
  batch = null;
  return parked;
}

export function unparkBatch(parked: ParkedBatch | null): void {
  if (!parked || batch || parked.run === "done") return;
  parked.parked = false;
  if (parked.run === "working") {
    running = parked;
    return;
  }
  batch = parked;
  startWatch(parked.folder);
  void replanBatch(parked.picks);
}

export async function restoreBatch(): Promise<boolean> {
  const raw = readPref(SAVED);
  if (!raw || !state.tree) return false;
  let saved: SavedBatch;
  try {
    saved = JSON.parse(raw) as SavedBatch;
  } catch (e) {
    console.warn("The saved batch is unreadable", e);
    savePref(SAVED, "");
    return false;
  }
  if (saved.root !== state.tree.root) return false;
  if (!inDownloads(saved.review)) await loadPath(saved.review).catch((e: unknown) => console.warn("The saved batch folder could not load", e));
  const review = inDownloads(saved.review) ? DOWNLOADS : findNode(saved.review);
  if (!review) {
    savePref(SAVED, "");
    return false;
  }
  // The panel closes a batch whose folder is not the one selected, so the selection goes back there first.
  // Opening Downloads already selects nothing; a select(null) after it would leave the virtual list.
  if (inDownloads(saved.review)) await openVirtual("downloads");
  else select(saved.folder);
  await openBatch({ folders: [saved.folder], files: [], label: "", review }, saved.picks, saved);
  return batch !== null;
}

export async function replanBatch(picks: Picks): Promise<void> {
  try {
    await load(picks);
  } catch (e) {
    reportError("error", e);
  }
}

// Renamed files keep their tick and their place in the batch; their rows follow too, so the new dry run does not take them for new files.
export async function followRenames(open: Batch, names: Map<string, string>): Promise<void> {
  const to = (name: string): string => names.get(name) ?? name;
  const given = new Set(names.values());
  open.only = open.only.map(to);
  // A name left over from a file that went away must not untick the one that takes it now.
  open.skipped = new Set([...open.skipped].filter((n) => names.has(n) || !given.has(n)).map(to));
  open.assigned = followAssignments(open.assigned, names);
  open.rows = open.rows.map((r) => (names.has(r.file) ? { ...r, file: to(r.file), name: r.name === r.file ? to(r.file) : r.name } : r));
  if (batch !== open) return;
  remember();
  try {
    // Read before the dry run, so the watcher does not plan these renames again but still sees what lands after.
    const list = await fileList(open.folder);
    if (batch === open) seen = list;
  } catch (e) {
    console.warn("Batch watch could not read the folder", e);
  }
  if (batch === open) await replanBatch(open.picks);
}

// Null gives the project its planned name, place and files back.
export async function overrideProject(project: string, next: ProjectOverride | null, files = false): Promise<void> {
  if (!batch) return;
  if (next) batch.overrides[project] = next;
  else delete batch.overrides[project];
  if (files) batch.assigned = new Map([...batch.assigned].filter(([, to]) => to !== project));
  remember();
  await replanBatch(batch.picks);
}

// An edited dictionary.md regroups the open dry run with the automations already ticked.
export function replanAfterDictionary(): void {
  if (batch) void replanBatch(batch.picks);
}

export function closeBatch(): void {
  stopWatch();
  batch = null;
  remember();
  notify();
}

// Panel order, which is also the order they apply in; each kind's flag makes it run on every file that lands in the folder.
export const AUTOMATIONS: { kind: keyof Picks; label: string; flag: string }[] = [
  { kind: "reduce", label: "Clean up names", flag: "auto-reduce" },
  { kind: "addDate", label: "Add date", flag: "auto-add-date" },
  { kind: "removeDate", label: "Remove date", flag: "auto-remove-date" },
  { kind: "sort", label: "Sort by projects", flag: "auto-sort" },
  { kind: "group", label: "Group by dictionary", flag: "auto-group" },
  { kind: "removeSymbols", label: "Remove symbols", flag: "auto-remove-symbols" },
];

export const autoKinds = (node: TreeNode): (keyof Picks)[] => AUTOMATIONS.filter((a) => node.flags.includes(a.flag)).map((a) => a.kind);

const autoPref = (kind: keyof Picks): string => `fm.automation.${kind}`;

export const savedPicks = (): Picks => Object.fromEntries(AUTOMATIONS.map((a) => [a.kind, readPref(autoPref(a.kind)) === "1"])) as unknown as Picks;

export function savePicks(picks: Picks): void {
  for (const { kind } of AUTOMATIONS) savePref(autoPref(kind), picks[kind] ? "1" : "0");
}

// A folder that already runs automations opens with those ticked, so the dry run shows what really happens to new files.
export function openBatchFrom(scope: ReviewScope): Promise<void> {
  const running = scope.review ? autoKinds(scope.review) : [];
  if (running.length > 0) savePicks(Object.fromEntries(AUTOMATIONS.map((a) => [a.kind, running.includes(a.kind)])) as unknown as Picks);
  return openBatch(scope, savedPicks());
}

export const labelsOf = (kinds: (keyof Picks)[]): string => AUTOMATIONS.filter((a) => kinds.includes(a.kind)).map((a) => a.label).join(", ");

// Writes only the flags that differ, so switching one automation does not touch the others.
export async function setAuto(review: TreeNode, kinds: (keyof Picks)[]): Promise<void> {
  for (const { kind, flag } of AUTOMATIONS) {
    const on = kinds.includes(kind);
    if (review.flags.includes(flag) !== on) await setReviewAutomation(review, kind, on);
  }
}

const BATCH_HUSH_MS = 8_000;

// Every file still under its old name means the run was refused before it touched any.
async function anyMoved(folder: string[], picked: PlannedFile[]): Promise<boolean> {
  try {
    const there = new Set((await api.listChildren(folder)).map((c) => c.name));
    return picked.some((r) => !there.has(r.file));
  } catch (e) {
    console.warn("The batch folder could not be read after the run", e);
    return true;
  }
}

// A refused run gives the batch back with its setup, or leaves it waiting in the tab it belongs to.
function settle(open: Batch, done: boolean): void {
  open.run = done ? "done" : undefined;
  // Closing it gave the old view back, so a reopened batch picks its view again.
  open.viewBefore = undefined;
  if (running !== open) return;
  running = null;
  if (done || batch) return;
  batch = open;
  remember();
  startWatch(open.folder);
  void replanBatch(open.picks);
}

export async function runBatch(): Promise<void> {
  if (!batch) return;
  const open = batch;
  const { folder, rows, dirs, right } = open;
  const shot = snapshotView(right);
  hush(BATCH_HUSH_MS);
  stopWatch();
  savePref(SAVED, "");
  const picked = rows.filter(isTicked);
  // The batch closes at once and the replay starts while the run works; the graph part waits for where the files really went.
  open.run = "working";
  running = open;
  batch = null;
  notify();
  const run = (async () => {
    const outcome = picked.length > 0 ? await api.applyAutomations(folder, picked) : { changed: 0, chained: [] };
    await refresh();
    return outcome;
  })();
  if (inDownloads(folder)) startReplay(shot, folder, picked, dirs, right, run.then((o) => o.chained, () => null));
  try {
    const { changed } = await run;
    settle(open, true);
    // A row given a project and no folder is sorted into a new worknode, which Ctrl+Z can take back.
    if (!inDownloads(folder) && picked.some((r) => r.project !== null && r.folder === null)) noteSorted();
    setStatus("info", changed > 0 ? `Automations changed ${plural(changed, "file")}.` : "No file changed.");
  } catch (e) {
    reportError("error", e);
    const moved = await anyMoved(folder, picked);
    if (!moved && inDownloads(folder)) skipReplay();
    settle(open, moved);
    await refresh();
  }
}
