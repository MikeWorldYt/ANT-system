// Details of the selected node; its name, and the status, owner and tags of a worknode, are edited here.
import { el } from "../../dom";
import { textButton } from "../../atoms/button";
import { checkbox } from "../../atoms/checkbox";
import { iconButton } from "../../atoms/icon-button";
import { textInput } from "../../atoms/text-input";
import { statusLabeled } from "../../atoms/status-mark";
import { isWorknode, nodeDetails, outputOf, ownerOf, tagsOf, UNKNOWN } from "../../../services/store/node-info";
import { renameTo, setDetails, setOutput, setTags, setUserFlag } from "../../../hooks/ops";
import { refocusSelection } from "../../../hooks/focus-return";
import { pickInside } from "../../../hooks/outputs";
import { setStatus } from "./status-line";
import { extensionArea } from "../../../extensions/panel";
import { detailFields, onDetailsChange, runDetailsAction } from "../../../extensions/details";
import { keyOf, selectedNode } from "../../../services/store/state";
import { growBox, revealRows, shrinkBox, toggleBox } from "../../../services/motion";
import { shownEntry } from "../../molecules/virtual-entry";
import { statusPicker, type StatusPicker } from "../../molecules/status-picker";
import { tagInput, tagList, type TagInput } from "../../molecules/tag-input";
import { tourSeen } from "../tour/onboarding-tour";
import { welcomeCard } from "./welcome-card";
import { suggestSearch } from "../../../services/ipc/api";
import { reportError } from "./status-line";
import type { TreeNode, WkbStatus } from "../../../services/ipc/types";

// Status, owner and tags live in info.json, so a broken file blocks them but not the rename.
const canEditFields = (n: TreeNode) => isWorknode(n) && !n.ghost && n.actions.changeType && !n.info?.error;
export const canEdit = (n: TreeNode) => n.actions.editDetails || n.actions.editFlags || n.actions.rename;
const termId = (label: string) => `details-term-${label.toLowerCase()}`;
const fieldId = (label: string) => `details-field-${label.toLowerCase()}`;
const labelled = (label: string) => ({ id: fieldId(label), "aria-labelledby": termId(label) });
const detailField = (...children: HTMLElement[]) => el("div", { class: "detail-field" }, ...children);
const termOf = (row: HTMLElement) => row.querySelector(":scope > dt")?.textContent ?? "";
export interface DetailsSection {
  element: HTMLElement;
  welcome: HTMLElement;
  render(): void;
  startEdit(): boolean;
}

export function createDetailsPanel(onEditEnd: () => void): DetailsSection {
  const list = el("dl", { class: "details" });
  const edit = iconButton("Edit details", "pencil", () => startEdit());
  const head = el("div", { class: "details-head" }, el("h3", { id: "details-title", class: "side-label" }, "Details"), edit);
  const empty = el("p", { class: "details-empty" }, "Select a folder to see its details.");
  const welcome = welcomeCard();
  // Set before the first render so only a later change animates.
  welcome.hidden = tourSeen();
  const element = el("section", { class: "side-section", "aria-labelledby": "details-title" }, head, list, empty, extensionArea());
  let editing: string | null = null;
  // Built once per editing key, so store notifications do not discard what was typed.
  let form: { key: string; inputs: Record<string, Node> } | null = null;
  let shownKey: string | null = null;
  let shownRows: HTMLElement[] = [];

  const stop = () => {
    editing = null;
    render();
    // Save and Cancel hand the keys back to the view; behind the board no view item can take them, so the pencil does.
    if (!refocusSelection(true) && !edit.hidden) edit.focus();
  };

  function controls(n: TreeNode): Record<string, Node> {
    const inputs: Record<string, Node> = {};
    let first: HTMLElement | null = null;
    let name: HTMLInputElement | null = null;
    let status: StatusPicker | null = null;
    let owner: HTMLInputElement | null = null;
    let tags: TagInput | null = null;
    let output: HTMLInputElement | null = null;
    let files: HTMLInputElement | null = null;

    if (n.actions.rename) {
      name = textInput({ class: "details-input", ...labelled("Name") });
      name.value = n.editableName;
      inputs.Name = el("div", { class: "details-name" }, el("span", { class: "name-fixed" }, n.fixedPrefix), name);
      first = name;
    }
    if (n.actions.editFlags) {
      files = checkbox(labelled("Allow files"));
      files.checked = n.flags.includes("data");
      inputs["Allow files"] = files;
      first ??= files;
    }
    if (canEditFields(n)) {
      status = statusPicker(n.status ?? null, labelled("Status"));
      owner = textInput({ class: "details-input", ...labelled("Owner"), placeholder: UNKNOWN });
      owner.value = ownerOf(n) ?? "";
      inputs.Status = status.button;
      const ownerChoices = el("div", { class: "owner-choices", hidden: "" });
      const ownerBox = el("div", { class: "owner-autocomplete" }, owner, ownerChoices);
      inputs.Owner = ownerBox;
      let ownerNames: string[] = [];
      const updateOwners = () => {
        const query = owner!.value.trim().toLowerCase();
        const matches = ownerNames.filter((value) => value.toLowerCase().includes(query) && value !== owner!.value).slice(0, 5);
        ownerChoices.hidden = matches.length === 0;
        ownerChoices.replaceChildren(...matches.map((value) => {
          const choice = el("button", { type: "button", class: "owner-choice" }, value);
          choice.addEventListener("mousedown", (event) => event.preventDefault());
          choice.addEventListener("click", () => { owner!.value = value; ownerChoices.hidden = true; });
          return choice;
        }));
      };
      owner.addEventListener("input", updateOwners);
      owner.addEventListener("focus", updateOwners);
      owner.addEventListener("blur", () => { ownerChoices.hidden = true; });
      void suggestSearch("owner", "")
        .then((owners) => { ownerNames = [...new Set(owners.map((item) => item.value).filter(Boolean))]; })
        .catch((e: unknown) => reportError("warning", e));
      first ??= owner;
      tags = tagInput(tagsOf(n), labelled("Tags"), async (prefix) => (await suggestSearch("tag", prefix)).map((s) => s.value));
      inputs.Tags = tags.element;
      const outputField = textInput({ class: "details-input", ...labelled("Output"), placeholder: UNKNOWN });
      outputField.value = outputOf(n) ?? "";
      const pick = iconButton("Choose the output folder", "link", async () => {
        const picked = await pickInside(n, true);
        if (!picked) return;
        if (picked.relative === null) setStatus("warning", "Pick a folder inside the worknode");
        else outputField.value = picked.relative;
      });
      pick.classList.add("details-output-pick");
      output = outputField;
      inputs.Output = el("div", { class: "details-name" }, outputField, pick);
    }

    const cancel = textButton("Cancel", undefined, stop);
    const save = textButton("Save", "btn-primary", async () => {
      // The store may have refreshed the node since the form was built.
      const current = selectedNode();
      const requestedName = name?.value.trim() ?? "";
      const nextTags = tags?.commit() ?? null;
      stop();
      if (!current) return;
      if (files && files.checked !== current.flags.includes("data") && !(await setUserFlag(current, files.checked))) return;
      if (output && output.value.trim() !== (outputOf(current) ?? "") && !(await setOutput(current, output.value.trim() || null))) return;
      if (nextTags && nextTags.join(", ") !== tagsOf(current).join(", ") && !(await setTags(current, nextTags))) return;
      const nextOwner = owner ? owner.value.trim() || UNKNOWN : null;
      const fieldsChanged = (status?.value && status.value !== current.status) || (nextOwner !== null && nextOwner !== (ownerOf(current) ?? UNKNOWN));
      if (fieldsChanged && !(await setDetails(current, (status?.value || null) as WkbStatus | null, nextOwner))) return;
      // A details save re-selects the node, so the rename works on its fresh copy.
      const fresh = selectedNode();
      if (name && fresh && requestedName && requestedName !== fresh.editableName) await renameTo(fresh, requestedName);
    });
    const onKey = (ev: KeyboardEvent) => {
      if (ev.key === "Escape") stop();
      else if (ev.key === "Enter") {
        ev.preventDefault();
        ev.stopPropagation();
        save.click();
      }
    };
    const fields: (HTMLElement | null)[] = [name, status?.button ?? null, owner, tags?.input ?? null, output, files];
    for (const field of fields) field?.addEventListener("keydown", onKey);
    queueMicrotask(() => first?.focus());
    inputs[""] = el("div", { class: "details-actions" }, cancel, save);
    return inputs;
  }

  function render(): void {
    const n = selectedNode();
    if (!n || (editing !== null && (editing !== keyOf(n.relParts) || !canEdit(n)))) editing = null;
    edit.hidden = !n || !canEdit(n);
    const entry = n ? null : shownEntry();
    const idle = n === null && entry === null;
    list.toggleAttribute("data-editing", editing !== null);
    // The card stays until the tour is taken or skipped, whatever is selected meanwhile.
    toggleBox(welcome, !tourSeen());
    empty.hidden = !idle || !welcome.hidden;
    list.hidden = n === null && entry === null;
    const ended = editing === null && form !== null;
    if (editing === null) form = null;
    else if (n && form?.key !== editing) form = { key: editing, inputs: controls(n) };
    const inputs = form?.inputs ?? {};
    const rows = (n ? nodeDetails(n) : entry ? [["Name", entry.label]] as [string, string][] : []).map(([k, v]) =>
      detailField(el("dt", { id: termId(k) }, k), el("dd", k === "Status" && n?.status ? { class: `st-${n.status}` } : {}, inputs[k] ?? (k === "Status" && n?.status ? statusLabeled(n.status) : k === "Tags" && n && tagsOf(n).length > 0 ? tagList(tagsOf(n)) : v))),
    );
    if (inputs["Allow files"]) rows.push(detailField(el("dt", { id: termId("Allow files") }, "Allow files"), el("dd", {}, inputs["Allow files"])));
    if (inputs[""]) rows.push(detailField(el("dd", {}, inputs[""])));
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
    if (ended) onEditEnd();
  }

  function startEdit(): boolean {
    const n = selectedNode();
    if (!n || !canEdit(n)) return false;
    editing = keyOf(n.relParts);
    render();
    return true;
  }

  onDetailsChange(render);
  return { element, welcome, render, startEdit };
}
