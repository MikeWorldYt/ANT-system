// Advanced page: the developer debug log, custom address-bar commands, its folder, the webview console, AI agent write access, id administration, held deletions and the way back to default preferences.
import { resetPreferences, changeSetting } from "../../../../hooks/ops";
import { startDebugLog } from "../../../../hooks/debug-log";
import { countHeldDeletions, eraseHeldDeletions, openDevtools, openLogsFolder, stopDebugLog } from "../../../../services/ipc/api";
import { plural } from "../../../../services/plural";
import { state } from "../../../../services/store/state";
import { confirmDialog, warningConfirmDialog } from "../../../organisms/dialogs/info-dialog/info-dialog";
import { reportError, setStatus } from "../../../organisms/bars/status-line";
import { buttonControl } from "../../../atoms/button";
import { switchControl } from "../../../atoms/switch";
import type { SettingsPage } from "../page";
import { customCommandsEditor } from "./custom-commands";

async function report(fn: () => Promise<void>): Promise<void> {
  try {
    await fn();
  } catch (e) {
    reportError("warning", e);
  }
}

async function toggleLogging(on: boolean): Promise<boolean> {
  if (!(await changeSetting("debugLogging", on))) return false;
  if (on) await startDebugLog();
  else await report(stopDebugLog);
  return true;
}

async function toggleAgentWrites(on: boolean): Promise<boolean> {
  const message = "AI agents connected through MCP will be able to create, rename, move and change folders in this storage. Deletes, moves and changes to many items still wait for your OK in this window.";
  if (on && !(await warningConfirmDialog("Let AI agents change this storage?", [message], "Allow changes", "danger"))) return false;
  return changeSetting("mcpWrites", on);
}

async function eraseHeld(): Promise<void> {
  const overdue = await countHeldDeletions();
  if (overdue === 0) return setStatus("info", "No deletions are waiting to be erased.");
  const line = `${plural(overdue, "deleted item")} older than 2 hours could not go to the Recycle Bin, as on a USB or network drive. Erasing removes them for good: they cannot be restored.`;
  if (!(await warningConfirmDialog("Erase held deletions?", [line], "Erase permanently", "danger"))) return;
  setStatus("info", `Erased ${plural(await eraseHeldDeletions(), "item")}.`);
}

export const advancedPage: SettingsPage = {
  id: "advanced",
  group: "System",
  title: "Advanced",
  icon: "pageAdvanced",
  rows: (ctx) => [
    { title: "Developer tools", control: () => buttonControl("Open devtools", () => void report(openDevtools)) },
    {
      title: "Debug logging",
      description: "Save more detail to help track down errors",
      control: () => switchControl("Debug logging", state.settings.debugLogging, toggleLogging),
    },
    { title: "Log files", control: () => buttonControl("Open logs folder", () => void report(openLogsFolder)) },
    {
      title: "Let AI agents change this storage",
      description: "Off: agents connected through MCP can only read. On: they can change folders, and deletes, moves and batches still ask you here first",
      control: () => switchControl("Let AI agents change this storage", state.settings.mcpWrites, toggleAgentWrites),
    },
    ...state.settings.mcpTrusted.map((kind) => ({
      title: `AI agents skip the OK for "${kind}"`,
      control: () => buttonControl("Forget", async () => void ((await changeSetting("mcpTrusted", state.settings.mcpTrusted.filter((k) => k !== kind))) && ctx.refresh())),
    })),
    {
      title: "Administrate identifiers",
      description: "Adds \"Reorder by id…\" to the context menu to renumber a folder's items",
      control: () => switchControl("Administrate identifiers", state.settings.adminIdentifiers, (on) => changeSetting("adminIdentifiers", on)),
    },
    {
      title: "Custom commands",
      description: "Each one shows in the address bar as \"> name\" and starts in the open folder. {path} becomes the folder as one argument; no shell runs unless \"Through cmd /c\" is on. Saved on this computer, not in the storage",
      control: customCommandsEditor,
    },
    {
      title: "Held deletions",
      description: "Drives without a Recycle Bin keep deleted items hidden in the storage after the 2 hours of Ctrl+Z, until you erase them here",
      control: () => buttonControl("Erase…", () => void report(eraseHeld), "danger"),
    },
    {
      title: "Reset preferences",
      description: "Does not delete your Worknodes, only the settings in this panel",
      control: () =>
        buttonControl(
          "Reset",
          async () => {
            if (!(await confirmDialog("Reset preferences", "Every setting in this window goes back to its default, and the warnings you chose not to see again come back. Your Worknodes are not touched.", "Reset"))) return;
            if (await resetPreferences()) ctx.refresh();
          },
          "danger",
        ),
    },
  ],
};
