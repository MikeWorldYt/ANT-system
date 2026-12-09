// Edits a group's name in its header; the field is carried over when a new dry run redraws the headers, so nothing typed is lost.
import { el, keepClicks } from "../../dom";
import { setStatus } from "../../organisms/bars/status-line";
import { batch } from "../../../hooks/automations/batch";
import { nameProblem, renameGroup } from "../../../hooks/automations/batch-group-actions";
import type { BatchGroup } from "../../../hooks/automations/batch-groups";

export interface GroupEditor {
  start(group: BatchGroup): void;
  // Puts the open field in a header being drawn again, if that group is the one being renamed.
  adopt(group: BatchGroup, label: HTMLElement): void;
  // Wraps the redraw, which takes the field out of the page for a moment.
  redraw(draw: () => void): void;
  focusToggle(key: string): void;
}

export function groupEditor(scope: HTMLElement): GroupEditor {
  let edit: { group: BatchGroup; input: HTMLInputElement; finish(save: boolean): void } | null = null;
  let moving = false;
  const header = (key: string): HTMLElement | null => scope.querySelector(`.batch-group[data-group="${CSS.escape(key)}"]`);
  const focusToggle = (key: string): void => header(key)?.querySelector<HTMLElement>(".batch-group-toggle")?.focus({ preventScroll: true });

  function start(group: BatchGroup): void {
    edit?.finish(true);
    const label = header(group.key)?.querySelector(".batch-group-name");
    if (!label || !batch) return;
    const owner = batch;
    const was = group.name;
    const input = el("input", { type: "text", class: "name-input batch-group-input", "aria-label": `Rename ${was}`, spellcheck: "false", maxlength: "200" });
    input.value = was;
    const finish = (save: boolean): void => {
      if (edit?.input !== input) return;
      const now = edit.group;
      edit = null;
      input.closest(".batch-group-name")?.replaceChildren(`${now.lead}${now.name}${now.tail}`);
      const next = input.value.trim();
      if (!save || !next || next === was || batch !== owner) return;
      const problem = nameProblem(next);
      if (problem) setStatus("warning", problem);
      else void renameGroup(now, next);
    };
    input.addEventListener("keydown", (ev) => {
      ev.stopPropagation();
      if (ev.isComposing || (ev.key !== "Enter" && ev.key !== "Escape")) return;
      ev.preventDefault();
      const typed = input.value.trim();
      // Enter on a name that cannot be used keeps the field open to fix it.
      const problem = ev.key === "Enter" && typed ? nameProblem(typed) : null;
      if (problem) {
        setStatus("warning", problem);
        return;
      }
      finish(ev.key === "Enter");
      focusToggle(group.key);
    });
    input.addEventListener("blur", () => {
      if (!moving) finish(true);
    });
    input.addEventListener("contextmenu", (ev) => ev.stopPropagation());
    keepClicks(input);
    edit = { group, input, finish };
    label.replaceChildren(group.lead, input, group.tail);
    input.focus();
    input.select();
  }

  function redraw(draw: () => void): void {
    const focused = document.activeElement;
    const toggle = focused && scope.contains(focused) && focused.matches(".batch-group-toggle") ? focused.closest<HTMLElement>(".batch-group")?.dataset.group : undefined;
    const input = edit?.input;
    const [from, to] = [input?.selectionStart ?? null, input?.selectionEnd ?? null];
    moving = true;
    try {
      draw();
    } finally {
      moving = false;
    }
    if (toggle !== undefined) focusToggle(toggle);
    if (!input) return;
    if (!input.isConnected) {
      edit = null;
      setStatus("warning", "The group being renamed is no longer in the batch.");
    } else if (focused === input) {
      input.focus({ preventScroll: true });
      input.setSelectionRange(from, to);
    }
  }

  return {
    start,
    redraw,
    focusToggle,
    adopt(group, label) {
      if (edit?.group.key !== group.key) return;
      edit.group = group;
      label.replaceChildren(group.lead, edit.input, group.tail);
    },
  };
}
