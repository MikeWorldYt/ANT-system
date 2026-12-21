// Storage-wide rename of legacy folder names: preview, apply the ready ones, report, and an optional undo.
import * as api from "../services/ipc/api";
import { migrateNamesDialog, migrateNamesReport } from "../components/organisms/dialogs/action-dialog/migrate-names-dialog";
import { setStatus, reportError } from "../components/organisms/bars/status-line";
import { refresh } from "./ops";
import type { NamesPlan } from "../services/ipc/types";

export async function migrateNames(plan: NamesPlan): Promise<void> {
  try {
    if (!(await migrateNamesDialog(plan))) return;
    const ready = plan.items.filter((item) => item.status.kind === "ready").map((item) => item.path);
    const report = await api.migrateNamesApply(ready);
    await refresh();
    const canUndo = await api.migrateNamesCanUndo();
    if (!(await migrateNamesReport(report, canUndo))) return;
    const restored = await api.migrateNamesUndo();
    await refresh();
    setStatus("info", `Restored ${restored.length} legacy names.`);
  } catch (e) {
    reportError("error", e, "Legacy names migration");
    await refresh();
  }
}
