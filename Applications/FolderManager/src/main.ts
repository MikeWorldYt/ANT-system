// Entry point: mounts the main window, then wires the store, backend events, shortcuts and startup work.
import "./styles/index.css";
import { createMainWindow } from "./components/windows/main-window";
import { openSettings } from "./components/windows/settings";
import { onDownloadsChanged, onDownloadsDictionary, onFileDrag, onNodeSaved, onReviewIndex, onStorageChanged, onUiRequest, onWindowFocus } from "./services/ipc/events";
import { flushNotify, flushSelection, rememberSelection, state, subscribe } from "./services/store/state";
import { clearStatus, currentOperationStatus, setStatus, reportError } from "./components/organisms/bars/status-line";
import { init, refresh, relistLevels } from "./hooks/ops";
import { relistSystem } from "./hooks/relist";
import { installTooltips } from "./components/organisms/tooltip/tooltip";
import { autoRefresh } from "./hooks/auto-refresh";
import { followFilterView } from "./hooks/filter-view";
import { dropStaleFilter } from "./services/store/scope-filter";
import { startIdleRefresh } from "./hooks/idle-refresh";
import { handleFileDrag } from "./hooks/file-drop";
import { answerAgent } from "./hooks/agent-ui";
import { installShortcuts } from "./hooks/shortcuts";
import { isRenderingOther, renderOther } from "./hooks/split";
import { closeTab, nextTab, openSearchTab, openTab, openSavedTabs, syncTabs } from "./hooks/tabs";
import { restoreFocus, trackFieldFocus } from "./hooks/focus-return";
import { checkForUpdates } from "./hooks/updates";
import { startBackups } from "./hooks/backups";
import { installDebugLog, startDebugLog } from "./hooks/debug-log";
import { applyAppearance } from "./hooks/appearance";
import { BATCH_VIEWS, batch as batchMode, replanAfterDictionary, restoreBatch } from "./hooks/automations/batch";
import { installBatchEscape } from "./hooks/automations/batch-escape";
import { installBatchUndo } from "./hooks/automations/batch-undo";
import { bindReplay } from "./hooks/automations/batch-replay";
import { readPref, savePref } from "./services/store/prefs";
import { startExtensions } from "./extensions/host";
import { plural } from "./services/plural";
import { onTourStart } from "./components/organisms/tour/onboarding-tour";
import { returningFromMenu } from "./components/organisms/menus/menu-popup-host";

const app = document.querySelector<HTMLDivElement>("#app");
if (!app) throw new Error("Missing #app mount point");

const { views, toolbar, navigator, tabBar, splitOverlay, search, panel, board, advanced, batch, nav, openSelected } = createMainWindow(app);
bindReplay({ viewChanged: () => toolbar.render() });
installBatchEscape();
installBatchUndo();
installShortcuts({
  focusSearch: () => search.focus("folders"),
  searchFiles: () => void openSearchTab(""),
  editPath: navigator.editPath,
  openSettings: () => void openSettings(),
  goUp: navigator.goUp,
  openSelected,
  toggleSidePanel: panel.toggleCollapsed,
  toggleNavPane: nav.toggle,
  editDetails: panel.editDetails,
  newTab: () => openTab(),
  closeTab: () => closeTab(),
  nextTab,
  pickView: toolbar.pickView,
});

// Tree, Columns and Graph cannot draw a batch: Tree gives way to List, the other two to the default view when the batch can use it, and each comes back after.
let lastBatch: typeof batchMode = null;
// The view the batch was drawn in, so a restored one comes back as a list or a grid.
const BATCH_VIEW = "fm.batch.view";
function followBatch(): void {
  if (batchMode) savePref(BATCH_VIEW, views.current().id);
  if (batchMode && batchMode.viewBefore === undefined) {
    const before = views.current().id;
    batchMode.viewBefore = before;
    if (!BATCH_VIEWS.includes(before)) {
      const preferred = state.settings.startView;
      views.switchTo((before === "graph" || before === "columns") && BATCH_VIEWS.includes(preferred) ? preferred : "list");
    }
  }
  // Only a closed batch gives a view back, and only one it had to leave; a batch parked in another tab keeps it for its return.
  const before = lastBatch?.viewBefore;
  if (!batchMode && lastBatch && !lastBatch.parked && before && !BATCH_VIEWS.includes(before) && views.current().id !== before) views.switchTo(before);
  lastBatch = batchMode;
}

subscribe(() => {
  if (isRenderingOther()) return;
  // The icons are drawn in the theme's colors, so those are set first.
  applyAppearance();
  openSavedTabs();
  followBatch();
  dropStaleFilter();
  followFilterView(views);
  // The view settles which folder it shows first, so the breadcrumb and the tab read that folder.
  views.current().render();
  toolbar.render();
  navigator.render();
  syncTabs();
  tabBar.render();
  splitOverlay.render();
  nav.render();
  renderOther();
  board.render();
  advanced.render();
  // The Advanced Search tab shows its own results, so the search bar steps aside there.
  search.element.hidden = state.virtual === "search";
  search.follow();
  batch.render();
  panel.render();
  rememberSelection();
});
// Input handlers read the drawn views, so a repaint still waiting for its frame lands before they run.
for (const type of ["keydown", "pointerdown", "click", "dblclick", "contextmenu"]) window.addEventListener(type, flushNotify, true);
window.addEventListener("pagehide", flushSelection);


let indexing = false;
onReviewIndex((e) => {
  if (e.phase === "started") {
    indexing = true;
    const operation = currentOperationStatus();
    setStatus("info", operation ? `${operation} Updating review index…` : "Rebuilding review index");
  } else if (e.failures.length > 0) {
    indexing = false;
    setStatus("warning", `Review index: ${plural(e.failures.length, "shortcut")} failed (${e.failures[0]})`);
  } else if (indexing) {
    indexing = false;
    const operation = currentOperationStatus();
    if (operation) setStatus("info", operation);
    else clearStatus();
  }
}).catch((e) => reportError("warning", e, "Review index updates unavailable"));
trackFieldFocus(() => views.current().focus());
// The webview's own focus events need no backend round trip, so arrows work at once; the backend's one repeats it after the relist.
window.addEventListener("focus", restoreFocus);
document.addEventListener("visibilitychange", () => {
  if (document.visibilityState === "visible") return restoreFocus();
  // A hidden window gets no animation frames and may be closed without another chance to save.
  flushNotify();
  flushSelection();
});
const FOCUS_GAP_MS = 5_000;
let lastFocusAt = 0;
onWindowFocus(() => {
  // Coming back from the context menu's own window is not coming back from another app.
  const quick = returningFromMenu() || Date.now() - lastFocusAt < FOCUS_GAP_MS;
  lastFocusAt = Date.now();
  void (quick ? Promise.resolve() : relistLevels(null)).finally(restoreFocus);
}).catch((e) => reportError("warning", e, "Refresh on focus unavailable"));

onDownloadsChanged((root) => void relistSystem(root)).catch((e) => reportError("warning", e, "Live Downloads updates unavailable"));

onDownloadsDictionary(replanAfterDictionary).catch((e) => reportError("warning", e, "Downloads dictionary updates unavailable"));

onStorageChanged((e) => {
  if (e.dictionary) replanAfterDictionary();
  void (e.rescan ? autoRefresh(() => refresh(false)) : relistLevels(e.folders));
}).catch((e) =>
  reportError("warning", e, "Live storage updates unavailable"),
);

onNodeSaved((relParts) => void relistLevels([relParts.slice(0, -1)])).catch((e) => reportError("warning", e, "Properties window updates unavailable"));

onFileDrag(handleFileDrag).catch((e) => reportError("warning", e, "File drop unavailable"));

onUiRequest((r) => void answerAgent(views, r)).catch((e) => reportError("warning", e, "Agent window tools unavailable"));

// The splash covers the window until the storage is open, so the interface never shows half drawn.
function hideSplash(): void {
  const splash = document.getElementById("splash");
  if (!splash) return;
  splash.classList.add("leaving");
  window.setTimeout(() => splash.remove(), 300);
}

installDebugLog();
installTooltips();

void init().then((ready) => {
  flushNotify();
  hideSplash();
  if (state.settings.debugLogging) void startDebugLog();
  startBackups();
  startIdleRefresh(() => refresh(false));
  startExtensions();
  // Continuing where the user left off keeps the last view; the default view is for a fresh start and new windows.
  if (state.settings.startView !== "continue" && state.settings.onLaunch !== "continue") {
    views.switchTo(state.settings.startView);
    toolbar.render();
  }
  views.current().focus();
  onTourStart({
    prepare: () => {
      views.switchTo("columns");
      toolbar.render();
    },
    currentView: () => views.current().id,
    showView: (id) => {
      views.switchTo(id);
      toolbar.render();
    },
  });
  // The tutorial no longer starts by itself; until it is taken, About and its Show tutorial button pulse instead.
  if (ready)
    void restoreBatch().then((open) => {
      const view = readPref(BATCH_VIEW);
      if (open && view && view !== "list" && BATCH_VIEWS.includes(view)) {
        views.switchTo(view);
        toolbar.render();
      }
    });
  // Every launch looks for a newer version; the setting only decides whether it installs unasked.
  void checkForUpdates();
});
