// Read-only details of the selected node, with the contents of its `.ant/info.json`.
import { el } from "../../dom";
import { textButton } from "../../atoms/button";
import { statusLabeled } from "../../atoms/status-mark";
import { nodeDetails, tagsOf } from "../../../services/store/node-info";
import { extensionArea } from "../../../extensions/panel";
import { detailFields, onDetailsChange, runDetailsAction } from "../../../extensions/details";
import { keyOf, selectedNode } from "../../../services/store/state";
import { growBox, revealRows, shrinkBox, toggleBox } from "../../../services/motion";
import { shownEntry } from "../../molecules/virtual-entry";
import { tagList } from "../../molecules/tag-input";
import { tourSeen } from "../tour/onboarding-tour";
import { welcomeCard } from "./welcome-card";
import { folderInfo } from "../../../services/ipc/api";
import { reportError } from "./status-line";
import type { FolderInfo } from "../../../services/ipc/types";

const termId = (label: string) => `details-term-${label.toLowerCase()}`;
const detailField = (...children: HTMLElement[]) => el("div", { class: "detail-field" }, ...children);
const termOf = (row: HTMLElement) => row.querySelector(":scope > dt")?.textContent ?? "";
const infoRows = (info: FolderInfo | null): [string, string][] => {
  if (!info) return [];
  const rows: [string, string | undefined][] = [["Info version", String(info.version)], ["Info date", info.date], ["Breadcrumb", info.breadcrumb], ["Holder", info.holder], ...Object.entries(info.extra)];
  return rows.filter((r): r is [string, string] => !!r[1]);
};
export interface DetailsSection {
  element: HTMLElement;
  welcome: HTMLElement;
  render(): void;
}

export function createDetailsPanel(): DetailsSection {
  const list = el("dl", { class: "details" });
  const head = el("div", { class: "details-head" }, el("h3", { id: "details-title", class: "side-label" }, "Details"));
  const empty = el("p", { class: "details-empty" }, "Select a folder to see its details.");
  const welcome = welcomeCard();
  // Set before the first render so only a later change animates.
  welcome.hidden = tourSeen();
  const element = el("section", { class: "side-section", "aria-labelledby": "details-title" }, head, list, empty, extensionArea());
  let shownKey: string | null = null;
  let shownRows: HTMLElement[] = [];
  let info: { key: string; value: FolderInfo | null } | null = null;
  let infoAsked: string | null = null;

  function loadInfo(key: string, relParts: string[]): void {
    if (infoAsked === key) return;
    infoAsked = key;
    folderInfo(relParts).then(
      (value) => {
        if (infoAsked !== key) return;
        info = { key, value };
        render();
      },
      (e: unknown) => reportError("error", e),
    );
  }

  function render(): void {
    const n = selectedNode();
    if (n) loadInfo(keyOf(n.relParts), n.relParts);
    else infoAsked = null;
    const entry = n ? null : shownEntry();
    const idle = n === null && entry === null;
    // The card stays until the tour is taken or skipped, whatever is selected meanwhile.
    toggleBox(welcome, !tourSeen());
    empty.hidden = !idle || !welcome.hidden;
    list.hidden = n === null && entry === null;
    const rows = (n ? nodeDetails(n) : entry ? [["Name", entry.label]] as [string, string][] : []).map(([k, v]) =>
      detailField(el("dt", { id: termId(k) }, k), el("dd", k === "Status" && n?.status ? { class: `st-${n.status}` } : {}, k === "Status" && n?.status ? statusLabeled(n.status) : k === "Tags" && n && tagsOf(n).length > 0 ? tagList(tagsOf(n)) : v)),
    );
    if (n && info?.key === keyOf(n.relParts)) for (const [k, v] of infoRows(info.value)) rows.push(detailField(el("dt", {}, k), el("dd", {}, v)));
    for (const ext of detailFields(n)) {
      for (const f of ext.fields) {
        const term = el("dt", {}, f.label, el("span", { class: "ext-source" },));
        const value = el("dd", {}, f.value);
        if (f.action && n) {
          const { id } = f.action;
          value.append(textButton(f.action.label, "ext-action", () => runDetailsAction(ext.extId, id, n)));
        }
        rows.push(detailField(term, value));
      }
    }
    // Another item re-reveals its values; the same item only grows or shrinks the rows that came or went.
    const key = n ? keyOf(n.relParts) : entry ? `entry:${entry.id}` : null;
    const sameItem = key !== null && key === shownKey;
    const names = new Set(rows.map(termOf));
    const gone = sameItem ? shownRows.filter((r) => !names.has(termOf(r))) : [];
    const children: HTMLElement[] = [...rows];
    // A removed row stays below the kept row it followed until it has shrunk.
    for (const r of gone) {
      const above = shownRows.slice(0, shownRows.indexOf(r)).reverse().find((x) => names.has(termOf(x)));
      r.inert = true;
      children.splice(above ? children.findIndex((c) => termOf(c) === termOf(above)) + 1 : 0, 0, r);
    }
    const had = new Set(shownRows.map(termOf));
    // Moving a field into the fresh rows blurs it, so focus goes back to it.
    const focused = document.activeElement;
    list.replaceChildren(...children);
    if (focused instanceof HTMLElement && focused !== document.activeElement && list.contains(focused)) focused.focus();
    if (key !== null && !sameItem) revealRows([...list.querySelectorAll("dd")]);
    else if (sameItem) {
      for (const r of rows) if (!had.has(termOf(r))) growBox(r);
      for (const r of gone) shrinkBox(r, () => r.remove());
    }
    shownKey = key;
    shownRows = rows;
  }

  onDetailsChange(render);
  return { element, welcome, render };
}
