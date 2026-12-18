// Worknode metadata block of the Properties window: the details panel's rows, with output, status, owner and tags edited and applied from the dialog's buttons.
import { el } from "../dom";
import { textButton } from "../atoms/button";
import { textInput } from "../atoms/text-input";
import { statusPicker } from "../molecules/status-picker";
import { OWNER_CHIPS, tagInput, tagList } from "../molecules/tag-input";
import { describeError, listAllChildren, setNodeDetails, setNodeOutput, setNodeTags, suggestSearch } from "../../services/ipc/api";
import { isWorknode, knownOwners, nodeDetails, outputOf, ownersOf, tagsOf, UNKNOWN } from "../../services/store/node-info";
import { shareNodeSaved } from "../../services/ipc/events";
import type { TreeNode, WkbStatus } from "../../services/ipc/types";

// Rows the General tab already shows from the item facts.
const SHOWN = ["name", "type", "created", "modified"];

export interface WorknodeEdit {
  element: HTMLElement;
  changed(): boolean;
  // The text of what went wrong, or null once every change is saved.
  apply(): Promise<string | null>;
  // Discards an open edit and returns to read mode; false when nothing was being edited.
  cancel(): boolean;
  editing(): boolean;
}

const termId = (label: string) => `prop-term-${label.toLowerCase()}`;
const labelled = (label: string) => ({ id: `prop-field-${label.toLowerCase()}`, "aria-labelledby": termId(label) });
const row = (key: string, content: Node | string) => el("div", { class: "prop-row" }, el("dt", { id: termId(key) }, `${key}:`), el("dd", { class: "prop-value" }, content));

// Same rule as the details panel: a broken info.json blocks these fields.
const canEditFields = (n: TreeNode) => !n.ghost && n.actions.changeType && !n.info?.error;

function editors(node: TreeNode, onChange: () => void): { fields: Record<string, HTMLElement>; read: Record<string, () => Node | string>; edit: Omit<WorknodeEdit, "element" | "cancel" | "editing"> & { reset(): void } } {
  let output = outputOf(node) ?? "";
  let status = node.status ?? "";
  let owners = ownersOf(node);
  let tags = tagsOf(node);
  const outputField = textInput({ class: "details-input", ...labelled("Output"), placeholder: UNKNOWN });
  outputField.value = output;
  const statusField = statusPicker(node.status ?? null, labelled("Status"));
  const ownersField = tagInput(owners, labelled("Owner"), async (prefix) => knownOwners((await suggestSearch("owner", prefix)).map((s) => s.value)), OWNER_CHIPS);
  const tagsField = tagInput(tags, labelled("Tags"), async (prefix) => (await suggestSearch("tag", prefix)).map((s) => s.value));
  outputField.addEventListener("input", onChange);
  // Closing the picked list hands focus back to the button, which is the only signal of a new choice.
  statusField.button.addEventListener("focus", onChange);
  for (const field of [ownersField, tagsField]) for (const type of ["input", "keyup", "click"]) field.element.addEventListener(type, onChange);

  const sameList = (a: string[], b: string[]) => a.join(", ") === b.join(", ");
  const outputChanged = () => outputField.value.trim() !== output;
  const statusChanged = () => statusField.value !== "" && statusField.value !== status;
  const ownersChanged = () => !sameList(ownersField.current(), owners);
  const tagsChanged = () => !sameList(tagsField.current(), tags);

  return {
    fields: { Output: outputField, Status: statusField.button, Owner: ownersField.element, Tags: tagsField.element },
    read: {
      Output: () => output || UNKNOWN,
      Status: () => statusField.button.textContent ?? UNKNOWN,
      Owner: () => owners.join(", ") || UNKNOWN,
      Tags: () => (tags.length > 0 ? tagList(tags) : UNKNOWN),
    },
    edit: {
      reset() {
        outputField.value = output;
        ownersField.reset(owners);
        statusField.set((status || null) as WkbStatus | null);
        tagsField.reset(tags);
      },
      changed: () => outputChanged() || statusChanged() || ownersChanged() || tagsChanged(),
      async apply() {
        try {
          if (outputChanged()) {
            const next = outputField.value.trim();
            await setNodeOutput(node.relParts, next || null);
            output = next;
          }
          const nextTags = tagsField.commit();
          if (!sameList(nextTags, tags)) {
            await setNodeTags(node.relParts, nextTags);
            tags = nextTags;
          }
          const nextOwners = ownersField.commit();
          if (statusChanged() || !sameList(nextOwners, owners)) {
            await setNodeDetails(node.relParts, (statusField.value || null) as WkbStatus | null, sameList(nextOwners, owners) ? null : nextOwners.join(", ") || UNKNOWN);
            status = statusField.value;
            owners = nextOwners;
          }
          return null;
        } catch (e) {
          return `Could not save the worknode details: ${describeError(e)}`;
        }
      },
    },
  };
}

export async function findNode(relParts: string[]): Promise<TreeNode | null> {
  const siblings = await listAllChildren(relParts.slice(0, -1));
  return siblings.find((n) => n.relParts.join("/") === relParts.join("/")) ?? null;
}

export function worknodeGroup(node: TreeNode | null, onChange: () => void): WorknodeEdit | null {
  if (!node || !isWorknode(node)) return null;
  const live = canEditFields(node) ? editors(node, onChange) : null;
  const plain = (key: string, value: string) => (key === "Tags" && tagsOf(node).length > 0 ? tagList(tagsOf(node)) : value);
  const cells: [string, Element, HTMLElement][] = [];
  const rows = nodeDetails(node)
    .filter(([key]) => !SHOWN.includes(key.toLowerCase()))
    .map(([key, value]) => {
      const r = row(key, plain(key, value));
      const editor = live?.fields[key];
      if (editor && r.lastElementChild) cells.push([key, r.lastElementChild, editor]);
      return r;
    });
  const group = el("div", { class: "prop-group" }, el("dl", {}, ...rows));
  const edit = textButton("Edit", "prop-button", () => {
    for (const [, cell, editor] of cells) cell.replaceChildren(editor);
    edit.hidden = true;
  });
  if (live && cells.length > 0) group.append(el("div", { class: "prop-section-actions" }, edit));
  return {
    element: group,
    changed: () => live?.edit.changed() ?? false,
    editing: () => !!live && edit.hidden === true,
    cancel() {
      if (!live || !edit.hidden) return false;
      live.edit.reset();
      for (const [key, cell] of cells) cell.replaceChildren(live.read[key]());
      edit.hidden = false;
      onChange();
      return true;
    },
    async apply() {
      const failure = (await live?.edit.apply()) ?? null;
      // A failed save may still have written some fields, so the main window reads the node again either way.
      const told = await shareNodeSaved(node.relParts).then(() => null, (e: unknown) => `Could not update the main window: ${describeError(e)}`);
      if (!failure && live && edit.hidden) {
        for (const [key, cell] of cells) cell.replaceChildren(live.read[key]());
        edit.hidden = false;
      }
      return failure ?? told;
    },
  };
}
