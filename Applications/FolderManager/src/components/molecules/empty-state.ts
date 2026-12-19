// What an empty list says in place of its rows, with the ways out when there are any; a status, so a screen reader reads it without it being a listbox child.
import { el, keepClicks } from "../dom";
import { textButton } from "../atoms/button";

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

export const emptyFolder = (className: string): HTMLElement => emptyState(className, "This folder is empty");

// Without options a listbox is none, so it turns into a group and the status inside is a valid child.
export const settleRole = (list: Element): void => list.setAttribute("role", list.querySelector('[role="option"]') ? "listbox" : "group");
