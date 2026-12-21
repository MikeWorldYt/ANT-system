// Legacy folder names are renamed storage-wide, so the user sees every rename and every skipped folder before and after.
import { el } from "../../../dom";
import { cancelButton, dialogButton } from "../../../atoms/button";
import { dialogText, openDialog } from "../dialog-shell";
import { actionDialog, colHeader, dialogTable } from "./action-dialog";
import type { NamesApplyItem, NamesApplyReport, NamesPlan, NamesPlanItem } from "../../../../services/ipc/types";

const trail = (path: string[]): string => path.slice(0, -1).join(" / ");

function planStatus(item: NamesPlanItem): string {
  if (item.status.kind === "ready") return "Ready";
  return `${item.status.kind === "conflict" ? "Conflict" : "Invalid"}: ${item.status.reason}`;
}

function planRow(item: NamesPlanItem): HTMLElement {
  const skipped = item.status.kind !== "ready";
  const row = el("tr", { ...(skipped ? { class: "dialog-row-skipped", "aria-disabled": "true" } : {}) },
    el("th", { scope: "row", title: item.path.join(" / ") }, el("strong", {}, item.oldName), el("small", {}, trail(item.path))),
    el("td", {}, el("strong", {}, item.newName)),
    el("td", {}, planStatus(item)));
  return row;
}

// Resolves to true on Apply; Apply is disabled when nothing is ready.
export function migrateNamesDialog(plan: NamesPlan): Promise<boolean> {
  const counts = `${plan.total} legacy names: ${plan.ready} ready, ${plan.conflicts} conflicts, ${plan.invalid} invalid. Only ready folders are renamed.`;
  const { view } = dialogTable("Legacy names", [colHeader(["Current Name"]), colHeader(["New Name"]), colHeader(["Status"])], plan.items.map(planRow));
  const { apply, closed } = actionDialog("Migrate legacy names", [dialogText(counts)], view, undefined, { later: "Cancel", apply: "Apply" });
  apply.disabled = plan.ready === 0;
  return closed.then((value) => value === "ok");
}

function reportStatus(item: NamesApplyItem): string {
  if (item.status.kind === "renamed") return "Renamed";
  return `${item.status.kind === "skipped" ? "Skipped" : "Failed"}: ${item.status.reason}`;
}

// Resolves to true when Undo is pressed; Undo is offered only when the backend can still revert the batch.
export function migrateNamesReport(report: NamesApplyReport, canUndo: boolean): Promise<boolean> {
  const summary = `${report.renamed} renamed, ${report.skipped} skipped.${report.stopped ? " The migration stopped early." : ""}`;
  const rows = report.items.map((item) => el("tr", {},
    el("th", { scope: "row", title: item.path.join(" / ") }, el("strong", {}, item.newName)),
    el("td", {}, reportStatus(item), ...item.warnings.map((w) => el("small", {}, w)))));
  const { view } = dialogTable("Migration report", [colHeader(["Name"]), colHeader(["Result"])], rows);
  const warnings = report.warnings.map(dialogText);
  const buttons = [cancelButton("Close"), ...(canUndo ? [dialogButton("Undo", "undo")] : [])];
  const { closed } = openDialog({ title: "Legacy names migrated", wide: true, body: [dialogText(summary), ...warnings, view], buttons });
  return closed.then((value) => value === "undo");
}
