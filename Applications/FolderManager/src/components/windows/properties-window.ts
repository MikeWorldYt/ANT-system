// The Properties window: Explorer's General tab for one item, read-only except the Hidden box of an ANT node, with a folder's totals filling in as they are counted, and a Customise tab for the support nodes and worknode defaults a node may hold.
import "../../styles/index.css";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { el } from "../dom";
import { checkbox } from "../atoms/checkbox";
import { textButton } from "../atoms/button";
import { textInput } from "../atoms/text-input";
import { describeError, itemProperties, itemTotals, outcomeDefaults, setNodeHidden, supportNodes } from "../../services/ipc/api";
import { hideScopeDialog } from "../organisms/dialogs/info-dialog/hide-scope-dialog";
import { onStatus } from "../organisms/bars/status-line";
import { createTitleBar } from "../organisms/bars/title-bar";
import { followAppearance } from "../../hooks/appearance";
import { onItemTotals, onNodeSaved } from "../../services/ipc/events";
import { customise } from "./properties-customise";
import type { Customise } from "./properties-customise";
import { tabs } from "./properties-tabs";
import { findNode, worknodeGroup } from "./properties-details";
import { fitToTextSize, openWindow, playReveal, revealItems, valuesOf, visibleValues } from "./properties-intro";
import type { WorknodeEdit } from "./properties-details";
import { antTypeName } from "../../services/store/node-info";
import { inSystem } from "../../services/ipc/types";
import type { ItemFacts, ItemTotals, TreeNode } from "../../services/ipc/types";

export interface PropertiesTarget {
  relParts: string[];
  icon: string;
}

const field = (label: string): [HTMLElement, HTMLElement] => {
  const value = el("dd", { class: "prop-value" });
  return [el("div", { class: "prop-row" }, el("dt", {}, label), value), value];
};

const flag = (label: string): [HTMLElement, HTMLInputElement] => {
  const box = checkbox({ disabled: "" });
  return [el("label", { class: "prop-flag" }, box, label), box];
};

export async function mountPropertiesWindow(target: PropertiesTarget): Promise<void> {
  const app = document.querySelector<HTMLDivElement>("#app");
  if (!app) throw new Error("Missing #app mount point");
  // The look comes first, so the title bar is never seen in the default theme.
  const lookFailure = await followAppearance(fitToTextSize).then(
    () => "",
    (e: unknown) => `Could not read the appearance settings: ${describeError(e)}`,
  );
  const name = textInput({ class: "prop-name", readonly: "", "aria-label": "Name" });
  const [kindRow, kind] = field("Type:");
  const [levelRow, level] = field("Level:");
  const location = textInput({ class: "prop-location", readonly: "", id: "prop-location", "aria-labelledby": "prop-location-term" });
  const locationRow = el("div", { class: "prop-row" }, el("dt", { id: "prop-location-term" }, "Location:"), el("dd", { class: "prop-value" }, location));
  const toEnd = (): void => {
    location.scrollLeft = location.scrollWidth;
  };
  const [sizeRow, size] = field("Size:");
  const [diskRow, onDisk] = field("Size on disk:");
  const [containsRow, contains] = field("Contains:");
  const [createdRow, created] = field("Created:");
  const [modifiedRow, modified] = field("Modified:");
  const [accessedRow, accessed] = field("Accessed:");
  const [readOnlyLabel, readOnly] = flag("Read-only");
  const [hiddenLabel, hidden] = flag("Hidden");
  const worknode = el("div", { class: "prop-worknode" });
  const sizes = el("dl", { class: "prop-group" }, sizeRow, diskRow, containsRow);
  const error = el("p", { class: "prop-error", role: "alert" }, lookFailure);
  // This window has no status line, so failures of the shared title bar and window effect show here.
  onStatus((_level, text) => {
    error.textContent = text;
  });
  const close = (): void => {
    getCurrentWindow().close().catch((e: unknown) => {
      error.textContent = `Could not close the window: ${describeError(e)}`;
    });
  };
  let custom: Customise | undefined;
  let details: WorknodeEdit | null = null;
  let busy = false;
  let savedHidden = false;
  // Only an ANT node's box is enabled; it goes through the app's hide mutation, which also marks the folder for the OS file manager.
  const hiddenChanged = (): boolean => !hidden.disabled && hidden.checked !== savedHidden;
  const dirty = (): boolean => !!custom?.changed() || !!details?.changed() || hiddenChanged();
  const ok = textButton("OK", "btn-primary prop-button", () => void commit(true));
  const cancel = textButton("Cancel", "prop-button", close);
  const apply = textButton("Apply", "prop-button", () => void commit(false));
  apply.disabled = true;
  const sync = (): void => {
    apply.disabled = busy || !dirty();
  };
  async function applyHidden(recursive: boolean): Promise<string | null> {
    try {
      await setNodeHidden(target.relParts, hidden.checked, recursive);
      savedHidden = hidden.checked;
      return null;
    } catch (e) {
      return `Could not ${hidden.checked ? "hide" : "show"} the folder: ${describeError(e)}`;
    }
  }
  async function commit(leave: boolean): Promise<void> {
    if (busy) return;
    if (!dirty()) {
      if (leave) close();
      return;
    }
    // The scope question comes before anything is saved; cancelling it keeps the window as it is.
    let recursive = true;
    if (hiddenChanged()) {
      const scope = await hideScopeDialog(hidden.checked, facts.name);
      if (scope === null) return;
      recursive = scope;
    }
    busy = true;
    error.textContent = "";
    ok.disabled = cancel.disabled = apply.disabled = true;
    const failure = (custom?.changed() ? await custom.apply() : null) ?? (details?.changed() ? await details.apply() : null) ?? (hiddenChanged() ? await applyHidden(recursive) : null);
    busy = false;
    ok.disabled = cancel.disabled = false;
    sync();
    if (failure) error.textContent = failure;
    else if (leave) close();
  }
  const icon = el("img", { class: "prop-icon", src: target.icon, alt: "", width: "32", height: "32", draggable: "false" });
  const general = el(
    "div",
    { class: "prop-body" },
    el("div", { class: "prop-head" }, icon, name),
    el("dl", { class: "prop-group" }, locationRow, kindRow, levelRow),
    sizes,
    el("dl", { class: "prop-group" }, createdRow, modifiedRow, accessedRow),
    worknode,
    el("dl", { class: "prop-group" }, el("div", { class: "prop-row" }, el("dt", {}, "Attributes:"), el("dd", { class: "prop-value prop-flags" }, readOnlyLabel, hiddenLabel))),
  );
  const pages = tabs("Properties");
  const main = el("main", { class: "prop-window prop-pending" }, pages.list, general, error, el("footer", { class: "prop-actions" }, ok, cancel, apply));
  app.replaceChildren(...createTitleBar(false), main);
  pages.add("General", general);
  const grown = openWindow().catch((e: unknown) => {
    error.textContent = `Could not open the window: ${describeError(e)}`;
  });
  document.addEventListener("keydown", (ev) => {
    if (ev.key !== "Escape" || ev.defaultPrevented) return;
    // A pending edit is discarded first; the window closes only when nothing is being edited.
    const cancelled = [custom?.cancel(), details?.cancel()].some(Boolean);
    if (cancelled) ev.preventDefault();
    else close();
  });
  ok.focus();

  const read = async <T>(what: string, load: () => Promise<T | null>): Promise<T | null> => {
    try {
      return await load();
    } catch (e) {
      error.textContent = `Could not read the ${what}: ${describeError(e)}`;
      return null;
    }
  };

  // Only a node that can hold support nodes or has an Outcomes folder gets the tab.
  const attachCustomise = async (): Promise<void> => {
    const [rows, defaults] = await Promise.all([read("support nodes", () => supportNodes(target.relParts)), read("worknode settings", () => outcomeDefaults(target.relParts))]);
    if (!rows && !defaults) return;
    custom = customise(target.relParts, rows, defaults, sync, (text) => {
      error.textContent = text;
    });
    general.after(custom.panel);
    pages.add("Customise", custom.panel);
  };

  const attachWorknode = (): void => {
    details = worknodeGroup(antNode, sync);
    if (!details) return;
    worknode.replaceChildren(details.element);
    revealItems(valuesOf(details.element), shown);
  };

  // A save in the main window reaches this copy of the node, unless an edit is open here.
  const followSaves = (): void => {
    onNodeSaved((relParts) => {
      if (relParts.join("/") !== target.relParts.join("/") || busy || details?.editing()) return;
      void read("storage type", () => findNode(target.relParts)).then((fresh) => {
        if (!fresh || busy || details?.editing()) return;
        antNode = fresh;
        details = worknodeGroup(fresh, sync);
        worknode.replaceChildren(...(details ? [details.element] : []));
        sync();
      });
    }).catch((e: unknown) => {
      error.textContent = `Could not follow changes from the main window: ${describeError(e)}`;
    });
  };

  let shown = 0;
  const showTotals = (t: ItemTotals): void => {
    size.textContent = formatBytes(t.size);
    onDisk.textContent = formatBytes(t.onDisk);
    contains.textContent = `${count(t.files)} Files, ${count(t.folders)} Folders`;
  };

  let facts: ItemFacts;
  let antNode: TreeNode | null = null;
  try {
    [facts, antNode] = await Promise.all([itemProperties(target.relParts), inSystem(target.relParts) ? null : read("storage type", () => findNode(target.relParts))]);
  } catch (e) {
    error.textContent = `Could not read the properties: ${describeError(e)}`;
    return;
  }
  const ant = facts.folder && antNode?.nodeType ? antNode : null;
  name.value = facts.name;
  kind.textContent = ant ? antTypeName(ant) : facts.kind;
  levelRow.hidden = !ant;
  level.textContent = String(target.relParts.length);
  location.value = facts.location;
  toEnd();
  window.addEventListener("resize", toEnd);
  created.textContent = formatStamp(facts.created);
  modified.textContent = formatStamp(facts.modified);
  accessed.textContent = formatStamp(facts.accessed);
  readOnly.checked = facts.readOnly;
  hidden.checked = savedHidden = facts.hidden;
  hidden.disabled = !ant?.actions.hide;
  hidden.addEventListener("change", sync);
  document.title = `${facts.name} Properties`;
  modifiedRow.hidden = accessedRow.hidden = facts.folder;
  containsRow.hidden = !facts.folder;
  if (!facts.folder) {
    size.textContent = formatBytes(facts.size ?? 0);
    onDisk.textContent = formatBytes(facts.onDisk ?? 0);
  } else size.textContent = onDisk.textContent = contains.textContent = "Calculating…";
  const values = [name, ...visibleValues([locationRow, kindRow, levelRow, sizeRow, diskRow, containsRow, createdRow, modifiedRow, accessedRow])];
  shown = values.length;
  revealItems(values, 0);
  // The attributes come last, the left box a moment before the right one.
  revealItems([readOnlyLabel], shown + 2);
  revealItems([hiddenLabel], shown + 5);
  void grown.then(() => playReveal(main));
  if (facts.folder && !inSystem(target.relParts)) {
    attachWorknode();
    followSaves();
  }
  if (facts.folder) void attachCustomise();
  if (!facts.folder) return;
  sizes.setAttribute("aria-busy", "true");
  let stop: (() => void) | undefined;
  let settled = false;
  try {
    stop = await onItemTotals((t) => {
      // A progress event can arrive after the answer; it must not overwrite the final numbers.
      if (!settled) showTotals(t);
    });
    const totals = await itemTotals(target.relParts);
    settled = true;
    if (totals) showTotals(totals);
  } catch (e) {
    settled = true;
    size.textContent = onDisk.textContent = contains.textContent = "Unavailable";
    error.textContent = `Could not count the contents: ${describeError(e)}`;
  } finally {
    stop?.();
    sizes.removeAttribute("aria-busy");
  }
}

const UNITS = ["KB", "MB", "GB", "TB"];

const count = (n: number): string => n.toLocaleString("en-US");

function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${count(bytes)} bytes`;
  let unit = -1;
  let value = bytes;
  while (value >= 1024 && unit < UNITS.length - 1) {
    value /= 1024;
    unit++;
  }
  const shown = value < 10 ? value.toFixed(2) : value < 100 ? value.toFixed(1) : value.toFixed(0);
  return `${shown} ${UNITS[unit]} (${count(bytes)} bytes)`;
}

function formatStamp(ms: number | null): string {
  if (ms === null) return "Unavailable";
  const at = new Date(ms);
  const day = at.toLocaleDateString("en-US", { year: "numeric", month: "long", day: "numeric" });
  return `${day}, ${at.toLocaleTimeString("en-US", { hour: "numeric", minute: "2-digit", second: "2-digit" })}`;
}
