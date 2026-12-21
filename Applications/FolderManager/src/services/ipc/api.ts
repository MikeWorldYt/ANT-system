// Single IPC surface: the only module that calls invoke.
import { Channel, invoke } from "@tauri-apps/api/core";
import { inSystem, isFmError } from "./types";
import { hiddenItemsShown } from "../store/view-prefs";
import type { WindowEffect } from "../store/state";
import type {
  AiClient,
  NamesApplyReport,
  NamesPlan,
  CustomCommand,
  FolderInfo,
  ApplyOutcome,
  BoardCard,
  CopyAnswer,
  HiddenChoice,
  DeletePreview,
  DropOutcome,
  EditableType,
  ExtraReview,
  FmError,
  IntakeReport,
  IdTarget,
  NewKind,
  Mutation,
  ReorderPlan,
  Resolution,
  RootCheck,
  SupportCheck,
  StorageInfo,
  TreeNode,
  TreeSnapshot,
  WkbStatus,
  Picks,
  PlannedFile,
  DictionaryIssue,
  ItemFacts,
  ItemTotals,
  MenuScreen,
  OutcomeDefaults,
  SupportRow,
} from "./types";

// The tutorial serves its in-memory Storage here, so while it runs no command reaches the backend.
type DemoHandler = (cmd: string, args?: Record<string, unknown>) => Promise<unknown>;
let demo: DemoHandler | null = null;
export function setDemoHandler(handler: DemoHandler | null): void {
  demo = handler;
}

async function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (demo) return (await demo(cmd, args)) as T;
  try {
    return await invoke<T>(cmd, args);
  } catch (e) {
    if (isFmError(e)) throw e;
    throw { kind: "internal", message: String(e) } satisfies FmError;
  }
}

export const getStorage = () => call<StorageInfo>("get_storage");
// The snapshot carries files too, so Hidden items is applied to every level it holds, not only to later listings.
const visibleOnly = (nodes: TreeNode[]): TreeNode[] => nodes.filter((n) => !n.concealed).map((n) => (n.children ? { ...n, children: visibleOnly(n.children) } : n));
const filterSnapshot = (tree: TreeSnapshot): TreeSnapshot => (hiddenItemsShown() ? tree : { ...tree, nodes: visibleOnly(tree.nodes) });
// Mutations hand back trees and levels read on disk, so they pass the same Hidden items filter.
export const visibleMutation = (m: Mutation): Mutation =>
  hiddenItemsShown() ? m : { ...m, tree: m.tree && filterSnapshot(m.tree), levels: m.levels.map((l) => ({ ...l, children: visibleOnly(l.children) })) };
export const loadTree = async () => filterSnapshot(await call<TreeSnapshot>("load_tree"));
export const refresh = async (full: boolean) => filterSnapshot(await call<TreeSnapshot>("refresh", { full }));
export const runIntake = () => call<IntakeReport>("run_intake");
export const acknowledgeIntake = (relParts: string[]) => call<void>("acknowledge_intake", { relParts });
export const checkRoot = () => call<RootCheck>("check_root");
export const checkSupportUpgrade = () => call<SupportCheck>("check_support_upgrade");
export const applySupportUpgrade = (relParts: string[]) => call<Mutation>("apply_support_upgrade", { relParts });
export const finishSupportUpgrade = (stamp: string) => call<string[]>("finish_support_upgrade", { stamp });
export const migrateNamesPlan = () => call<NamesPlan>("migrate_names_plan");
export const migrateNamesApply = (relParts?: string[][]) => call<NamesApplyReport>("migrate_names_apply", { relParts: relParts ?? null });
export const migrateNamesCanUndo = () => call<boolean>("migrate_names_can_undo");
export const migrateNamesUndo = () => call<string[]>("migrate_names_undo");
export const checkExtraReviews = () => call<ExtraReview[]>("check_extra_reviews");
export const mergeExtraReview = (relParts: string[]) => call<Mutation>("merge_extra_review", { relParts });
export const previewInvalid = (rows: { relParts: string[]; resolution: Resolution }[]) => call<string[]>("preview_invalid", { rows });
export const resolveInvalid = (relParts: string[], resolution: Resolution) => call<Mutation>("resolve_invalid", { relParts, resolution });
// Native folder paths start with a marker; the backend takes it apart as the folder to use and the names below it.
const native = (relParts: string[]) => ({ root: relParts[0], relParts: relParts.slice(1) });
// One call per native folder, as each call names a single one.
const byRoot = (targets: string[][]): string[][][] => [...new Set(targets.map((t) => t[0]))].map((root) => targets.filter((t) => t[0] === root));
// Hidden, system and dot files reach the views only when Hidden items is on.
export const listChildren = async (relParts: string[]): Promise<TreeNode[]> => {
  const nodes = await (inSystem(relParts) ? call<TreeNode[]>("list_downloads", native(relParts)) : call<TreeNode[]>("list_children", { relParts }));
  // A listing carries the level below it too, so the filter goes all the way down.
  return hiddenItemsShown() ? nodes : visibleOnly(nodes);
};
interface NodeMoves {
  name: string;
  moveUp: boolean;
  moveDown: boolean;
}
type ListingEvent = { kind: "batch"; nodes: TreeNode[] } | { kind: "done"; moves: NodeMoves[] };
export interface ChildListing {
  done: Promise<TreeNode[] | null>;
  cancel(): void;
}
// A random start, so an id from before a reload never names a listing the backend still runs.
let listingRequest = Math.floor(Math.random() * 0x40000000);
// The rows arrive in batches while the backend reads the folder; done holds them all, or null once cancelled.
export function streamChildren(relParts: string[], onBatch: (nodes: TreeNode[]) => void): ChildListing {
  if (demo) {
    const done = listChildren(relParts).then((nodes) => {
      onBatch(nodes);
      return nodes;
    });
    return { done, cancel: () => undefined };
  }
  const request = (listingRequest = (listingRequest + 1) % 0x100000000);
  const all: TreeNode[] = [];
  let open = true;
  let finish: (nodes: TreeNode[] | null) => void = () => undefined;
  let fail: (e: unknown) => void = () => undefined;
  const done = new Promise<TreeNode[] | null>((resolve, reject) => {
    finish = resolve;
    fail = reject;
  });
  const channel = new Channel<ListingEvent>();
  channel.onmessage = (event) => {
    if (!open) return;
    if (event.kind === "batch") {
      const nodes = hiddenItemsShown() ? event.nodes : visibleOnly(event.nodes);
      all.push(...nodes);
      onBatch(nodes);
      return;
    }
    // The move arrows need the whole level, so the backend sends them once it is read.
    const byName = new Map(all.map((n) => [n.name, n]));
    for (const m of event.moves) {
      const n = byName.get(m.name);
      if (n) n.actions = { ...n.actions, moveUp: m.moveUp, moveDown: m.moveDown };
    }
    open = false;
    finish(all);
  };
  call<void>("stream_children", { request, relParts, onEvent: channel }).catch((e: unknown) => {
    if (!open) return;
    open = false;
    fail(e);
  });
  return {
    done,
    cancel() {
      if (!open) return;
      open = false;
      finish(null);
      call<void>("cancel_listing", { request }).catch((e: unknown) => console.warn("Could not stop a folder listing", e));
    },
  };
}
// A reorder renames concealed folders too, so they are listed whatever Hidden items says.
export const listAllChildren = (relParts: string[]) => call<TreeNode[]>("list_children", { relParts });
// Answers arrive as folder-size events, one per folder, while the call runs.
export const folderSizes = (targets: string[][]) => call<void>("folder_sizes", { targets });
export const renameNode = (relParts: string[], newEditable: string) => call<Mutation>("rename_node", { relParts, newEditable });
export const setNodeType = (relParts: string[], typeBase: EditableType, status: WkbStatus | null) => call<Mutation>("set_node_type", { relParts, typeBase, status });
export const openNode = (relParts: string[]) => inSystem(relParts) ? call<void>("open_download", native(relParts)) : call<void>("open_node", { relParts });
export const revealNode = (relParts: string[]) => inSystem(relParts) ? call<void>("reveal_download", native(relParts)) : call<void>("reveal_node", { relParts });
export const renameDownload = (relParts: string[], newName: string) => call<void>("rename_download", { ...native(relParts), newName });
export const createDownloadFolder = (relParts: string[], name: string) => call<string>("create_download_folder", { ...native(relParts), name });
export const pasteIntoDownloads = (relParts: string[]) => call<string[]>("paste_into_downloads", native(relParts));
export const pinDictionaryFile = (folder: string[], entry: string | null, file: string) => call<void>("pin_dictionary_file", { folder, entry, file });
export const renameDictionaryEntry = (folder: string[], entry: string, to: string) => call<void>("rename_dictionary_entry", { folder, entry, to });
// Refuses a destination the run could not use, before anything is saved.
export const checkBatchTarget = (folder: string[], target: string[], create: boolean) => call<void>("check_batch_target", { folder, target, create });
export const dropIntoDownloads = (relParts: string[], paths: string[]) => call<string[]>("drop_into_downloads", { ...native(relParts), paths });
export interface NativeOutcome {
  placed: { source: number; name: string; path: string }[];
  failures: string[];
}
export const placeInNative = (target: string[], sources: string[][], paths: string[], copy: boolean) => call<NativeOutcome>("place_in_native", { ...native(target), sources, paths, copy });
export const deleteDownloads = async (targets: string[][]): Promise<void> => {
  for (const group of byRoot(targets)) await call<void>("delete_downloads", { root: group[0]?.[0], targets: group.map((t) => t.slice(1)) });
};
export const setFavorite = (relParts: string[], on: boolean) => call<Mutation>("set_favorite", { relParts, on });
export const setImportant = (relParts: string[], on: boolean) => call<Mutation>("set_important", { relParts, on });
export const fileImage = (relParts: string[], large: boolean) =>
  inSystem(relParts) ? call<string | null>("download_image", { ...native(relParts), large }) : call<string | null>("file_image", { relParts, large });
export const previewImage = (relParts: string[]) =>
  inSystem(relParts) ? call<string | null>("download_image", { ...native(relParts), large: true, preview: true }) : call<string | null>("file_image", { relParts, large: true, preview: true });
export const setLinkHidden =(relParts: string[], on: boolean) => call<Mutation>("set_link_hidden", { relParts, on });
export const setUserFlag = (relParts: string[], on: boolean, flag: "data" | "autom" = "data") => call<Mutation>("set_user_flag", { relParts, on, flag });
export const answerCopy = (relParts: string[], answer: CopyAnswer) => call<void>("answer_copy", { relParts, answer });
export const getSettings = () => call<Record<string, string>>("get_settings");
export const setSetting = (key: string, value: string) => call<void>("set_setting", { key, value });
export interface PendingSetting {
  key: string;
  value: string;
}
export const pendingSettings = () => call<PendingSetting[]>("pending_settings");
export const confirmSettings = (settings: PendingSetting[]) => call<void>("confirm_settings", { settings });
export const setWindowEffect = (effect: WindowEffect) => call<void>("set_window_effect", { effect });
export const openLink = (link: "issues" | "mail" | "changelog" | "docs") => call<void>("open_link", { link });
export interface BackupEntry {
  name: string;
  path: string;
}
export type StorageHealth =
  | { state: "ok"; path: string }
  | { state: "noDatabase"; path: string; backup: { name: string; label: string } | null }
  | { state: "notFound"; path: string };
export const storageHealth = () => call<StorageHealth>("storage_health");
export const useLatestBackup = (stamp: string) => call<void>("use_latest_backup", { stamp });
export const prepareScan = (stamp: string) => call<void>("prepare_scan", { stamp });
export const changeStoragePath = (path: string) => call<string>("change_storage_path", { path });
export interface KnownStorage {
  path: string;
  name: string;
  exists: boolean;
}
export const knownStorages = () => call<KnownStorage[]>("known_storages");
export const forgetStorage = (path: string) => call<void>("forget_storage", { path });
export const createStorage = (parent: string, name: string) => call<string>("create_storage", { parent, name });
export const renameListedStorage = (path: string, name: string) => call<string>("rename_listed_storage", { path, name });
export const moveListedStorage = (path: string, destination: string) => call<string>("move_listed_storage", { path, destination });
export const revealStorage = (path: string) => call<void>("reveal_storage", { path });
export interface StorageLocation {
  label: string;
  path: string;
}
export const storageLocations = () => call<StorageLocation[]>("storage_locations");
export interface RenameStatus {
  old: string;
  new: string;
  revertible: boolean;
}
export const renameStorage = (newName: string, stamp: string) => call<string>("rename_storage", { newName, stamp });
export const revertStorageRename = (stamp: string) => call<string>("revert_storage_rename", { stamp });
export const storageRenameStatus = () => call<RenameStatus | null>("storage_rename_status");
export const syncSchedule = (on: boolean) => call<void>("sync_schedule", { on });
export const scheduledTaskProblems = () => call<string[]>("scheduled_task_problems");
export const backupNow = (stamp: string) => call<string>("backup_now", { stamp });
export const backupIfDue = (stamp: string) => call<string | null>("backup_if_due", { stamp });
export const listBackups = () => call<BackupEntry[]>("list_backups");
export const restoreBackup = (name: string, stamp: string) => call<void>("restore_backup", { name, stamp });
export const backupSchedule = (on: boolean) => call<void>("backup_schedule", { on });
export const resetSettings = () => call<void>("reset_settings");
export const startDebugLog = (stamp: string) => call<string>("start_debug_log", { stamp });
export const stopDebugLog = () => call<void>("stop_debug_log");
export const logDebug = (level: "info" | "warning" | "error", message: string) => call<void>("log_debug", { level, message });
export const openLogsFolder = () => call<void>("open_logs_folder");
export const openDevtools = () => call<void>("open_devtools");
export const setNodeDetails = (relParts: string[], status: WkbStatus | null, owner: string | null) => call<Mutation>("set_node_details", { relParts, status, owner });
export const setNodeTags = (relParts: string[], tags: string[]) => call<Mutation>("set_node_tags", { relParts, tags });
export const setNodeHidden = (relParts: string[], on: boolean, recursive: boolean) => call<Mutation>("set_node_hidden", { relParts, on, recursive });
export const listHiddenChoices = (parent: string[]) => call<HiddenChoice[]>("list_hidden_choices", { parent });
export const createTemplate = (identifier: string, name: string, description: string | null) => call<string[]>("create_template", { identifier, name, description });
export const setOutcomeDefault = (relParts: string[], key: string, value: string | null) => call<Mutation>("set_outcome_default", { relParts, key, value });
export const setNodeOutput = (relParts: string[], output: string | null) => call<Mutation>("set_node_output", { relParts, output });
export const deliverOutput = (relParts: string[], date: string, all: boolean) => call<Mutation>("deliver_output", { relParts, date, all });
export const restoreOutput = (relParts: string[]) => call<Mutation>("restore_output", { relParts });
export const addNode = (relParts: string[], kind: NewKind) => call<Mutation>("add_node", { relParts, kind });
export const addPlainFolder = (parent: string[]) => call<Mutation>("add_plain_folder", { parent });
export const addChild = (relParts: string[], kind: NewKind) => call<Mutation>("add_child", { relParts, kind });
export const reorderPlan = (parentRelParts: string[]) => call<ReorderPlan>("reorder_plan", { parentRelParts });
export const reorderIds = (parentRelParts: string[], targets: IdTarget[]) => call<Mutation>("reorder_ids", { parentRelParts, targets });
export const dropFiles = (target: string[], paths: string[], replace: string[] = []) => call<DropOutcome>("drop_files", { target, paths, replace });
export const pasteFiles = (target: string[]) => call<DropOutcome>("paste_files", { target });
export const moveFilesIn = (sources: string[][], target: string[], copy: boolean) => call<DropOutcome>("move_files_in", { sources, target, copy });
// keepName is the name an undone move takes back when it is still free.
export const moveFolder = (source: string[], destination: string[], copy: boolean, keepName: string | null = null) => call<Mutation>("move_folder", { source, destination, copy, keepName });
export const dropCopies = () => call<boolean>("drop_copies");
// The drop effect Explorer chose: 2 when the items were moved out of the storage.
export const startDragOut = (targets: string[][]) => call<number>("start_drag_out", { targets });
export interface ShortcutCreated {
  name: string;
  folder: string;
}
export const createShortcutIn = (target: string[], folder: string) => call<ShortcutCreated>("create_shortcut_in", { target, folder });
export const copyItems = (targets: string[][], cut: boolean) =>
  targets.every(inSystem) && byRoot(targets).length <= 1 ? call<void>("copy_downloads", { root: targets[0]?.[0], targets: targets.map((t) => t.slice(1)), cut }) : call<void>("copy_items", { targets, cut });
export const createFileShortcutIn = (target: string[], folder: string) => call<ShortcutCreated>("create_file_shortcut_in", { target, folder });
export const setReviewAutomation = (relParts: string[], automation: keyof Picks, on: boolean) => call<Mutation>("set_review_automation", { relParts, automation, on });
export const planAutomations = (folder: string[], only: string[], picks: Picks) => call<PlannedFile[]>("plan_automations", { folder, only, ...picks });
export const openDictionaryWindow = (folder: string[]) => call<void>("open_dictionary_window", { folder });
export const openPropertiesWindow = (relParts: string[], icon: string, zoom: number) => call<void>("open_properties_window", { relParts, icon, zoom });
export const growPropertiesWindow = (animate: boolean, zoom: number) => call<void>("grow_properties_window", { animate, zoom });
export const prepareMenuPopup = () => call<void>("prepare_menu_popup");
// The anchor is in physical pixels from the main window's client corner.
export const menuPopupScreen = (x: number, y: number) => call<MenuScreen>("menu_popup_screen", { x, y });
export const placeMenuPopup = (r: { x: number; y: number; width: number; height: number }, show: boolean) => call<void>("place_menu_popup", { ...r, show });
export const hideMenuPopup = () => call<void>("hide_menu_popup");
export const passMenuClicks = (through: boolean) => call<void>("pass_menu_clicks", { through });
export const focusMainWindow = () => call<void>("focus_main_window");
export const itemProperties =(relParts: string[]) => call<ItemFacts>("item_properties", { relParts });
// Null when the window closed before the walk ended; partial totals arrive as events meanwhile.
export const itemTotals = (relParts: string[]) => call<ItemTotals | null>("item_totals", { relParts });
// Null when the item cannot hold support folders.
export const supportNodes = (relParts: string[]) => call<SupportRow[] | null>("support_nodes", { relParts });
// Null when the item has no Outcomes folder to hold worknode defaults.
export const outcomeDefaults = (relParts: string[]) => call<OutcomeDefaults | null>("outcome_defaults", { relParts });
export const addSupportNode = (relParts: string[], kind: string) => call<Mutation>("add_support_node", { relParts, kind });
export const removeSupportNode = (relParts: string[], name: string) => call<Mutation>("remove_support_node", { relParts, name });
export const readDictionary = (folder: string[]) => call<string>("read_dictionary", { folder });
export const checkDictionary = (text: string) => call<DictionaryIssue[]>("check_dictionary", { text });
export const saveDictionary = (folder: string[], text: string) => call<DictionaryIssue[]>("save_dictionary", { folder, text });
// Resolves null when the build was cancelled.
export const buildDictionaryAi = (folder: string[], text: string) => call<string | null>("build_dictionary_ai", { folder, text });
export const cancelDictionaryBuild = (folder: string[]) => call<boolean>("cancel_dictionary_build", { folder });
export const applyAutomations = (folder: string[], rows: PlannedFile[]) => call<ApplyOutcome>("apply_automations", { folder, rows });
export const renameFile = (relParts: string[], newName: string) => call<Mutation>("rename_file", { relParts, newName });
export const deleteFile = (relParts: string[]) => call<Mutation>("delete_file", { relParts });
export const inspectDelete =(relParts: string[]) => call<DeletePreview>("inspect_delete", { relParts });
export const deleteNode = (relParts: string[], expectGhost: boolean, confirmNonEmpty: boolean) => call<Mutation>("delete_node", { relParts, expectGhost, confirmNonEmpty });
export const answerUiRequest = (id: number, value: unknown, error: string | null) => call<void>("answer_ui_request", { id, value, error });
export const searchNodes = (query: string) => call<string[][]>("search_nodes", { query });
export const listFavorites = () => call<string[][]>("list_favorites");
export const systemFolders = () => call<string[]>("system_folders");
export const listReview = () => call<string[][]>("list_review");
export const listWorknodes = () => call<string[][]>("list_worknodes");
export const canUndoProjectSort = () => call<boolean>("can_undo_project_sort");
export const undoProjectSort = () => call<Mutation>("undo_project_sort");
export const setBoard = (cards: BoardCard[]) => call<Mutation>("set_board", { cards });
// Search ids come from the listing counter, since the backend keeps both kinds of cancel flag in one registry.
async function cancellable<T>(signal: AbortSignal | undefined, run: (request: number) => Promise<T>, empty: T): Promise<T> {
  if (signal?.aborted) return empty;
  const request = (listingRequest = (listingRequest + 1) % 0x100000000);
  const stop = () => call<void>("cancel_search", { request }).catch((e: unknown) => console.warn("Could not stop a search", e));
  signal?.addEventListener("abort", stop, { once: true });
  try {
    return await run(request);
  } finally {
    signal?.removeEventListener("abort", stop);
  }
}
export function searchDisk(query: string, onHit: (parts: string[]) => void, signal?: AbortSignal): Promise<void> {
  const channel = new Channel<string[]>();
  channel.onmessage = onHit;
  return cancellable(signal, (request) => call<void>("search_disk", { request, query, onHit: channel }), undefined);
}
export interface FileHit {
  folder: string[];
  name: string;
}
export const searchFiles = (query: string, signal?: AbortSignal) => cancellable(signal, (request) => call<FileHit[]>("search_files", { request, query }), []);
export interface Suggestion {
  value: string;
  label: string;
  hint: string;
}
export const suggestSearch = (key: string, prefix: string, within?: string) => call<Suggestion[]>("suggest_search", { key, prefix, within: within ?? null });
export interface UpdateInfo {
  current: string;
  latest: string;
}
export const checkUpdate = (manual: boolean, beta: boolean) => call<UpdateInfo | null>("check_update", { manual, beta });
export const startUpdate = (beta: boolean) => call<void>("start_update", { beta });
export const skipVersion = (version: string) => call<void>("skip_version", { version });
export type ExtensionPermission = "tree:read" | "menu:context" | "panel:own" | "details:field";
export interface ExtensionInfo {
  id: string;
  name: string;
  version: string;
  description: string;
  author: string;
  permissions: string[];
  trust: "validated" | "unvalidated";
  enabled: boolean;
  status: "ok" | "rejected";
  reason: string | null;
  needsConfirmation: boolean;
}
export interface RegistryEntry {
  id: string;
  name: string;
  version: string;
  description: string;
  author: string;
  permissions: string[];
  installed: boolean;
}
export interface ExtensionPreview {
  token: string;
  id: string;
  name: string;
  version: string;
  description: string;
  author: string;
  permissions: string[];
  size: number;
  alreadyInstalled: boolean;
}
export const listExtensions = () => call<ExtensionInfo[]>("list_extensions");
export const setExtensionEnabled = (id: string, enabled: boolean) => call<void>("set_extension_enabled", { id, enabled });
export const readExtensionEntry = (id: string) => call<string>("read_extension_entry", { id });
export const removeExtension = (id: string) => call<void>("remove_extension", { id });
export const listRegistry = () => call<RegistryEntry[]>("list_registry");
export const installRegistryExtension = (id: string) => call<ExtensionInfo>("install_registry_extension", { id });
export const inspectExtensionRepo = (url: string) => call<ExtensionPreview>("inspect_extension_repo", { url });
export const installInspectedExtension = (token: string) => call<ExtensionInfo>("install_inspected_extension", { token });

export const consoleNames = () => call<string[]>("console_names");
export const getCustomCommands = () => call<CustomCommand[]>("get_custom_commands");
export const setCustomCommands = (list: CustomCommand[]) => call<void>("set_custom_commands", { list });
export const runConsoleCommand = (name: string, relParts: string[]) => call<void>("run_console_command", { name, relParts });
export const folderInfo = (relParts: string[]) => call<FolderInfo | null>("folder_info", { relParts });
export const aiClients = () => call<AiClient[]>("ai_clients");
export const aiConnect = (id: AiClient["id"]) => call<AiClient>("ai_connect", { id });
export const aiDisconnect = (id: AiClient["id"]) => call<AiClient>("ai_disconnect", { id });
export const aiRestartClient = (id: AiClient["id"]) => call<AiClient>("ai_restart_client", { id });
export const aiConfigSnippet = () => call<string>("ai_config_snippet");

const path = (parts: string[]) => parts.join("/") || "root";

export function describeError(e: unknown): string {
  if (!isFmError(e)) return `Unexpected error: ${String(e)}`;
  switch (e.kind) {
    case "storageNotFound":
      return `No ANT storage found from ${e.start}`;
    case "invalidName":
      return `Invalid name "${e.name}": ${e.reason}`;
    case "invalidPath":
      return `Invalid path ${path(e.relParts)}: ${e.reason}`;
    case "notFound":
      return `${path(e.relParts)} no longer exists`;
    case "stale":
      return `${path(e.relParts)} changed on disk, the tree was reloaded`;
    case "alreadyExists":
      return `A folder named "${e.name}" already exists`;
    case "locked":
      return `${path(e.relParts)} is a locked ${e.nodeType} folder`;
    case "reserved":
      return `${path(e.relParts)} is reserved and cannot be changed`;
    case "ghostNotAllowed":
      return `Not allowed on a missing folder: ${e.op}`;
    case "depthLimit":
      return "Maximum depth reached";
    case "notMovable":
      return "This folder cannot be moved";
    case "needsConfirmation":
      return `Folder is not empty (${e.files} files, ${e.dirs} folders), confirm to delete`;
    case "io":
      return `${e.op} failed on ${e.path}: ${e.message}`;
    case "rolledBack":
      return `${e.op} failed and was rolled back: ${e.cause}`;
    case "inconsistent":
      return `${e.op} failed and the rollback was incomplete: ${e.cause}. Check ${e.rollbackErrors.length} affected paths`;
    case "internal":
      return `Internal error: ${e.message}`;
    case "clipboardEmpty":
      return "The clipboard has no files to paste";
    case "newerDatabase":
      return `${e.path} was written by a newer Folder Manager. Update the app to open this Storage`;
  }
}

export const cancelTransfer = (id: number) => call<void>("cancel_transfer", { id });
export const pauseTransfer = (id: number, paused: boolean) => call<void>("pause_transfer", { id, paused });
export const fitTransferWindow = (compact: number, expanded: number, animate: boolean, zoom: number) => call<boolean>("fit_transfer_window", { compact, expanded, animate, zoom });
export const dismissTransferWindow = () => call<void>("dismiss_transfer_window");
export const beginDelete = (targets: string[][]) => call<number>("begin_delete", { targets });
export const endDelete = (id: number) => call<void>("end_delete", { id });
export const pdfPage = (relParts: string[], page: number) => call<{ url: string; count: number } | null>("pdf_page", { relParts, page });
export const undoDelete = () => call<{ relParts: string[]; left: number } | null>("undo_delete");
export const countHeldDeletions = () => call<number>("count_held_deletions");
export const eraseHeldDeletions = () => call<number>("erase_held_deletions");
