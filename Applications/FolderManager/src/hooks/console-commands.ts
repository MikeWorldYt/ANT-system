// Runs an address-bar terminal or custom command in the folder the user has open.
import { inSystem } from "../services/ipc/types";
import { runConsoleCommand } from "../services/ipc/api";
import { findNode, state } from "../services/store/state";
import { clearStatus, reportError } from "../components/organisms/bars/status-line";

// Virtual places such as search or favorites hold no folder of their own, so they give the storage root (no parts).
function openFolderParts(): string[] {
  const parts = state.selectedKey?.split("/") ?? [];
  const dir = findNode(parts)?.file ? parts.slice(0, -1) : parts;
  return state.virtual === null || inSystem(dir) ? dir : [];
}

export async function runConsole(name: string): Promise<void> {
  try {
    await runConsoleCommand(name, openFolderParts());
    clearStatus();
  } catch (e) {
    reportError("error", e);
  }
}
