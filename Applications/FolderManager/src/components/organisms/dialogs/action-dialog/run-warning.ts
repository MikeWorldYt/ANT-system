// Run now changes files at once and mostly for good, so it first says in numbers what the ticked rows will do.
import { el } from "../../../dom";
import { cancelButton, dialogButton } from "../../../atoms/button";
import { checkbox } from "../../../atoms/checkbox";
import { openDialog } from "../dialog-shell";
import { plural } from "../../../../services/plural";
import { readPref, savePref, WARNING_SKIPS } from "../../../../services/store/prefs";
import { inDownloads } from "../../../../services/ipc/types";
import { batch, isTicked } from "../../../../hooks/automations/batch";
import { batchGroups } from "../../../../hooks/automations/batch-groups";

const SKIP_KEY = WARNING_SKIPS.run;

export async function confirmRun(): Promise<boolean> {
  const open = batch;
  if (!open) return false;
  const rows = open.rows.filter(isTicked);
  if (rows.length === 0 || readPref(SKIP_KEY) === "1") return true;
  const renamed = rows.filter((r) => r.name !== r.file).length;
  const groups = batchGroups(rows);
  const moved = groups.reduce((sum, g) => sum + g.files.length, 0);
  const created = groups.filter((g) => !g.exists).length;
  const lines = [
    ...(renamed > 0 ? [`${plural(renamed, "file")} renamed`] : []),
    ...(moved > 0 ? [`${plural(moved, "file")} moved to ${plural(groups.length, "folder")}${created > 0 ? `, ${created} of them new` : ""}`] : []),
  ];
  const sorted = !inDownloads(open.folder) && rows.some((r) => r.project !== null && r.folder === null);
  const skip = checkbox({ id: "run-warning-skip" });
  const body = [
    el("p", { class: "dialog-text" }, "The ticked files change now:"),
    el("ul", { class: "dialog-text" }, ...lines.map((l) => el("li", {}, l))),
    el("p", { class: "dialog-text" }, ...(sorted ? ["Ctrl+Z only takes files back out of the new project folders; the rest ", el("u", {}, "cannot be undone"), "."] : ["This ", el("u", {}, "cannot be undone"), "."])),
    el("label", { class: "dialog-check", for: "run-warning-skip" }, skip, "Don't show again"),
  ];
  const ok = (await openDialog({ title: "Run these automations?", tone: "warning", body, buttons: [cancelButton(), dialogButton("Run", "ok", "primary")] }).closed) === "ok";
  if (ok && skip.checked) savePref(SKIP_KEY, "1");
  return ok && batch === open;
}
