// What an empty list says in place of its rows, with the ways out when there are any; a status, so a screen reader reads it without it being a listbox child.
import { el, keepClicks } from "../dom";
import { textButton } from "../atoms/button";
import { addChild } from "../../hooks/ops";
import { select } from "../../services/store/state";
import type { TreeNode } from "../../services/ipc/types";

export interface EmptyAction {
  label: string;
  run: () => void;
}

export function emptyState(className: string, message: string, ...actions: EmptyAction[]): HTMLElement {
  const box = el("div", { class: `empty-state ${className}`, role: "status" }, el("p", {}, message));
  for (const { label, run } of actions) {
    const button = textButton(label, undefined, run);
    keepClicks(button);
    box.append(button);
  }
  return box;
}

// Adding comes first when the folder takes it; going up selects the parent, and a top folder goes to the Storage root.
export function emptyFolder(className: string, node: TreeNode): HTMLElement {
  const { relParts, actions } = node;
  const add: EmptyAction[] = actions.addChild || actions.addFolder ? [{ label: actions.addFolder ? "New folder" : "New node", run: () => void addChild(node, "node") }] : [];
  return emptyState(className, "This folder is empty", ...add, { label: "Go up", run: () => select(relParts.length > 1 ? relParts.slice(0, -1) : null) });
}

// Without options a listbox is none, so it turns into a group and the status inside is a valid child.
export const settleRole = (list: Element): void => list.setAttribute("role", list.querySelector('[role="option"]') ? "listbox" : "group");
