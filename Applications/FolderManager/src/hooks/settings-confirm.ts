// Agent and update settings that came with the Storage stay at their defaults until the user keeps them on this computer.
import * as api from "../services/ipc/api";
import { applySettings, notify } from "../services/store/state";
import { warningConfirmDialog } from "../components/organisms/dialogs/info-dialog/info-dialog";
import { reportError } from "../components/organisms/bars/status-line";

const LABELS: Record<string, string> = {
  mcpWrites: "Let AI agents change this storage",
  mcpTrusted: "AI actions that skip the OK",
  autoUpdate: "Check for updates automatically",
  installUpdates: "Install updates automatically",
  betaUpdates: "Receive beta updates",
};

function shown(value: string): string {
  try {
    const list: unknown = JSON.parse(value);
    if (Array.isArray(list)) return list.join(", ");
  } catch (e) {
    console.warn("Pending setting is not a list", e);
  }
  return value;
}

const line = (p: api.PendingSetting) => `${LABELS[p.key] ?? p.key}: ${p.value === "true" ? "on" : p.value === "false" ? "off" : shown(p.value)}`;

export async function confirmPendingSettings(): Promise<void> {
  try {
    const pending = await api.pendingSettings();
    if (pending.length === 0) return;
    const intro = "This Storage holds these settings, but they are not confirmed on this computer, so the defaults apply. If you set them yourself, keep them once. If this Storage came from someone else, leave them unless you trust it.";
    if (!(await warningConfirmDialog("Keep these settings?", [intro, ...pending.map(line)], "Keep"))) return;
    await api.confirmSettings(pending);
    applySettings(await api.getSettings());
    notify();
  } catch (e) {
    reportError("warning", e, "Settings");
  }
}
