// Switching an automation on changes every file that lands later, with no undo, so the first time asks first.
import { el } from "../../../dom";
import { cancelButton, dialogButton } from "../../../atoms/button";
import { checkbox } from "../../../atoms/checkbox";
import { openDialog } from "../dialog-shell";
import { readPref, savePref, WARNING_SKIPS } from "../../../../services/store/prefs";

const SKIP_KEY = WARNING_SKIPS.automation;

export async function confirmAutomation(): Promise<boolean> {
  if (readPref(SKIP_KEY) === "1") return true;
  const skip = checkbox({ id: "automation-warning-skip" });
  const body = [
    el("p", { class: "dialog-text" }, "From now on, every file that lands in this folder is changed ", el("strong", {}, "automatically"), ", and ", el("u", {}, "it cannot be undone"), "."),
    el("p", { class: "dialog-text" }, "Check the format and rules first, and keep out any file that should not change."),
    el("label", { class: "dialog-check", for: "automation-warning-skip" }, skip, "Don't show again"),
  ];
  const ok = (await openDialog({ title: "Turn on this automation?", tone: "warning", body, buttons: [cancelButton(), dialogButton("Turn on", "ok", "primary")] }).closed) === "ok";
  if (ok && skip.checked) savePref(SKIP_KEY, "1");
  return ok;
}
