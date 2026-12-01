// Worknode metadata block of the Properties window: the details panel's rows, with output, status, owner and tags edited and applied from the dialog's buttons.
import { el } from "../dom";
import { textInput } from "../atoms/text-input";
import { statusPicker } from "../molecules/status-picker";
import { tagInput, tagList } from "../molecules/tag-input";
import { describeError, listAllChildren, setNodeDetails, setNodeOutput, setNodeTags } from "../../services/ipc/api";
import { isWorknode, nodeDetails, outputOf, ownerOf, tagsOf, UNKNOWN } from "../../services/store/node-info";
import type { TreeNode, WkbStatus } from "../../services/ipc/types";

// Rows the General tab already shows from the item facts.
const SHOWN = ["name", "type", "created", "modified"];

export interface WorknodeEdit {
  element: HTMLElement;
  changed(): boolean;
  // The text of what went wrong, or null once every change is saved.
  apply(): Promise<string | null>;
}

const termId = (label: string) => `prop-term-${label.toLowerCase()}`;
const labelled = (label: string) => ({ id: `prop-field-${label.toLowerCase()}`, "aria-labelledby": termId(label) });
const row = (key: string, content: Node | string) =>
  el("div", { class: "prop-row" }, el("dt", { id: termId(key) }, `${key}:`), el("dd", { class: "prop-value" }, content));

// Same rule as the details panel: a broken info.json blocks these fields.
const canEditFields = (n: TreeNode) => !n.ghost && n.actions.changeType && !n.info?.error;

function editors(node: TreeNode, onChange: () => void): { fields: Record<string, HTMLElement>; edit: Omit<WorknodeEdit, "element"> } {
  let output = outputOf(node) ?? "";
  let status = node.status ?? "";
  let owner = ownerOf(node) ?? "";
  let tags = tagsOf(node);
  const outputField = textInput({ class: "details-input", ...labelled("Output"), placeholder: UNKNOWN });
  outputField.value = output;
  const statusField = statusPicker(node.status ?? null, labelled("Status"));
  const ownerField = textInput({ class: "details-input", ...labelled("Owner"), placeholder: UNKNOWN });
  ownerField.value = owner;
  const tagsField = tagInput(tags, labelled("Tags"));
  outputField.addEventListener("input", onChange);
  ownerField.addEventListener("input", onChange);
  // Closing the picked list hands focus back to the button, which is the only signal of a new choice.
  statusField.button.addEventListener("focus", onChange);
  for (const type of ["input", "keyup", "click"]) tagsField.element.addEventListener(type, onChange);

  const sameTags = (a: string[], b: string[]) => a.join(", ") === b.join(", ");
  const outputChanged = () => outputField.value.trim() !== output;
  const statusChanged = () => statusField.value !== "" && statusField.value !== status;
  const ownerChanged = () => ownerField.value.trim() !== owner;
  const tagsChanged = () => !sameTags(tagsField.current(), tags);

  return {
    fields: { Output: outputField, Status: statusField.button, Owner: ownerField, Tags: tagsField.element },
    edit: {
      changed: () => outputChanged() || statusChanged() || ownerChanged() || tagsChanged(),
      async apply() {
        try {
          if (outputChanged()) {
            const next = outputField.value.trim();
            await setNodeOutput(node.relParts, next || null);
            output = next;
          }
          const nextTags = tagsField.commit();
          if (!sameTags(nextTags, tags)) {
            await setNodeTags(node.relParts, nextTags);
            tags = nextTags;
          }
          if (statusChanged() || ownerChanged()) {
            const nextOwner = ownerField.value.trim();
            await setNodeDetails(node.relParts, (statusField.value || null) as WkbStatus | null, nextOwner || UNKNOWN);
            status = statusField.value;
            owner = nextOwner;
          }
          return null;
        } catch (e) {
          return `Could not save the worknode details: ${describeError(e)}`;
        }
      },
    },
  };
}

export async function worknodeGroup(relParts: string[], onChange: () => void): Promise<WorknodeEdit | null> {
  const siblings = await listAllChildren(relParts.slice(0, -1));
  const node = siblings.find((n) => n.relParts.join("/") === relParts.join("/"));
  if (!node || !isWorknode(node)) return null;
  const live = canEditFields(node) ? editors(node, onChange) : null;
  const rows = nodeDetails(node)
    .filter(([key]) => !SHOWN.includes(key.toLowerCase()))
    .map(([key, value]) => {
      const editor = live?.fields[key];
      if (editor) return row(key, editor);
      return row(key, key === "Tags" && tagsOf(node).length > 0 ? tagList(tagsOf(node)) : value);
    });
  return {
    element: el("dl", { class: "prop-group" }, ...rows),
    changed: () => live?.edit.changed() ?? false,
    apply: () => live?.edit.apply() ?? Promise.resolve(null),
  };
}
