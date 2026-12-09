// Main window layout: the navigation row with toolbar and search, the views beside the board and side panel, and the status line.
import { el } from "../dom";
import { createNavigator } from "../organisms/bars/navigator";
import { createSearchBar } from "../organisms/bars/search-bar";
import { createSidePanel } from "../organisms/bars/side-panel";
import { createStatusLine } from "../organisms/bars/status-line";
import { createTabBar } from "../organisms/bars/tab-bar";
import { createTitleBar } from "../organisms/bars/title-bar";
import { createToolbar, type ViewPicker } from "../organisms/bars/toolbar";
import { installContextMenu, installNavMenu } from "../organisms/menus/context-menu";
import { installDragOut } from "../../hooks/drag-out";
import { installFolderMove } from "../../hooks/folder-move";
import { installMarquee } from "../../hooks/marquee";
import { refocusSelection } from "../../hooks/focus-return";
import { trackPasteTarget } from "../../hooks/paste-target";
import { bindPanes, focusedViews } from "../../hooks/split";
import { bindTabs, openSearchTab } from "../../hooks/tabs";
import { createViewSwitcher, rememberView } from "../../hooks/view-switch";
import { openFolder } from "../../hooks/path-actions";
import { keyOf, selectedNode, state } from "../../services/store/state";
import { openSettings } from "./settings";
import { createBatchView } from "./views/batch-view";
import { createBoardView } from "./views/board-view";
import { createAdvancedSearchView } from "./views/advanced-search-view";
import { createSplitOverlay } from "./split-overlay";
import { createColumnsView } from "./views/columns-view";
import { createCardsView, createDetailsView, createGridView, createListView } from "./views/grid-view";
import { createGraphView } from "./views/graph-view";
import { createNavPane } from "../organisms/bars/nav-pane";

export function createMainWindow(app: HTMLElement) {
  const host = el("section", { class: "tree-host", "aria-label": "Storage" });
  const rightHost = el("section", { class: "tree-host", "aria-label": "Split storage" });
  const panes = el("div", { class: "panes" }, host, rightHost);
  const leftViews = createViewSwitcher(host, [createCardsView(), createColumnsView(), createGridView(), createListView(), createDetailsView(), createGraphView()]);
  const rightViews = createViewSwitcher(rightHost, [createCardsView(), createColumnsView(), createGridView(), createListView(), createDetailsView(), createGraphView()]);
  const views = focusedViews(leftViews.modes);
  const nav = createNavPane();
  for (const pane of [host, rightHost, nav.element]) {
    trackPasteTarget(pane);
    installDragOut(pane);
    installFolderMove(pane);
    installMarquee(pane);
    // A press on empty background leaves focus on the page; a frame later the clicks and any band have settled the selection.
    pane.addEventListener("pointerup", () => requestAnimationFrame(() => refocusSelection()));
  }
  const viewPicker: ViewPicker = {
    modes: views.modes,
    active: () => views.current().id,
    folder: () => views.current().openFolder?.(),
    onSelect: (id) => {
      // The next view keeps the folder on screen instead of entering the selected one.
      const shown = views.current().openFolder?.();
      state.showing = shown === undefined ? undefined : shown && keyOf(shown.relParts);
      state.entering = null;
      views.switchTo(id);
      rememberView(id);
      toolbar.render();
      // The batch draws itself as a list or a grid, and nothing else asks it to redraw on a view change.
      batch.render();
    },
  };
  const toolbar = createToolbar(viewPicker);
  const navigator = createNavigator(() => views.current().openFolder?.());
  bindPanes({ host, views: leftViews }, { host: rightHost, views: rightViews }, navigator);
  bindTabs(navigator, views);
  const splitOverlay = createSplitOverlay(panes, host, rightHost);
  const tabBar = createTabBar();
  const search = createSearchBar((term) => void openSearchTab(term));
  navigator.element.prepend(...toolbar.navLead);
  navigator.element.append(search.element, ...toolbar.trailing);
  const openSelected = () => {
    const n = selectedNode();
    if (n?.actions.open) void openFolder(n);
  };
  const panel = createSidePanel({ openSelected, openSettings: (pageId) => void openSettings(pageId) });
  // The board stands beside the views, outside the host, so their drag, drop and marquee never reach its cards.
  const board = createBoardView(panes, panel.editDetails);
  const advanced = createAdvancedSearchView();
  // The Advanced Search box sits above the views, which list its results.
  const stage = el("div", { class: "stage" }, advanced.element, panes);
  const batchViews = [createBatchView(panes, false), createBatchView(panes, true)];
  const batch = { render: () => batchViews.forEach((b) => b.render()) };
  const main = el("main", { class: "app-main" }, nav.element, nav.handle, stage, board.element, ...batchViews.map((b) => b.element), ...panel.elements);
  app.append(...createTitleBar(), tabBar.element, navigator.element, main, createStatusLine());
  installContextMenu(panes, () => views.current().focus(), viewPicker);
  installNavMenu(nav.element, () => nav.element.querySelector<HTMLElement>(".tree")?.focus({ preventScroll: true }));
  return { views, toolbar, navigator, tabBar, splitOverlay, search, panel, board, advanced, batch, nav, openSelected };
}
