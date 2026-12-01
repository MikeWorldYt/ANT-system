// Explorer's question when a folder is hidden or shown: only the folder, or its subfolders and files too.
import { el } from "../../../dom";
import { cancelButton, dialogButton } from "../../../atoms/button";
import { radio } from "../../../atoms/checkbox";
import { dialogText } from "../dialog-shell";
import { infoDialog } from "./info-dialog";

// Resolves to true for subfolders and files too, false for the folder only, null when cancelled.
export async function hideScopeDialog(on: boolean, what: string): Promise<boolean | null> {
  const only = radio({ name: "hide-scope", value: "only" });
  const all = radio({ name: "hide-scope", value: "all", checked: "" });
  const choice = (input: HTMLInputElement, text: string) => el("label", { class: "dialog-choice" }, input, text);
  const choices = el("div", { class: "dialog-choices", role: "radiogroup", "aria-label": "Scope of the change" }, choice(only, "Apply changes to this folder only"), choice(all, "Apply changes to this folder, subfolders and files"));
  const value = await infoDialog({
    title: "Confirm attribute changes",
    body: [dialogText(`You chose to ${on ? "hide" : "show"} ${what}. Do you want to apply this change to:`), choices],
    buttons: [dialogButton("OK", "ok", "primary"), cancelButton()],
    focus: () => all.focus(),
  });
  return value === "ok" ? all.checked : null;
}
