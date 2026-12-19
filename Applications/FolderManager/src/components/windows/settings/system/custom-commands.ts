// Editor for the custom address-bar commands; only this window can change them, and the backend checks every save.
import { describeError, getCustomCommands, setCustomCommands } from "../../../../services/ipc/api";
import type { CustomCommand } from "../../../../services/ipc/types";
import { el } from "../../../dom";
import { buttonControl } from "../../../atoms/button";
import { checkbox } from "../../../atoms/checkbox";
import { iconButton } from "../../../atoms/icon-button";
import { textInput } from "../../../atoms/text-input";

export function customCommandsEditor(): HTMLElement {
  const list = el("ul", { class: "sw-cmds", "aria-label": "Custom commands" });
  const status = el("div", { class: "sw-cmd-status", role: "status" });
  let entries: CustomCommand[] = [];

  async function save(): Promise<void> {
    try {
      await setCustomCommands(entries);
      status.textContent = "";
    } catch (e) {
      status.textContent = `Not saved: ${describeError(e)}`;
    }
  }

  function change(i: number, patch: Partial<CustomCommand>): void {
    entries = entries.map((c, at) => (at === i ? { ...c, ...patch } : c));
    void save();
  }

  function move(from: number, to: number): void {
    const next = [...entries];
    const [item] = next.splice(from, 1);
    if (!item || to < 0 || to > next.length) return;
    next.splice(to, 0, item);
    entries = next;
    void save().then(() => {
      render();
      list.querySelectorAll<HTMLElement>(".sw-cmd-name")[to]?.focus();
    });
  }

  function field(label: string, value: string, placeholder: string, apply: (v: string) => void, extra = ""): HTMLInputElement {
    const input = textInput({ class: `sw-input ${extra}`.trim(), "aria-label": label, placeholder, value });
    input.addEventListener("change", () => apply(input.value.trim()));
    return input;
  }

  function option(label: string, checked: boolean, apply: (on: boolean) => void): HTMLElement {
    const box = checkbox();
    box.checked = checked;
    box.addEventListener("change", () => apply(box.checked));
    return el("label", { class: "sw-cmd-option" }, box, label);
  }

  function row(c: CustomCommand, i: number): HTMLElement {
    const remove = iconButton(`Remove ${c.name || "command"}`, "trash", () => {
      entries = entries.filter((_, at) => at !== i);
      render();
      void save();
    });
    return el(
      "li",
      { class: "sw-cmd" },
      field("Name", c.name, "name", (v) => change(i, { name: v }), "sw-cmd-name"),
      field("Command line", c.command, "code {path}", (v) => change(i, { command: v })),
      option("Own console window", c.ownWindow, (on) => change(i, { ownWindow: on })),
      option("Through cmd /c", c.shell, (on) => change(i, { shell: on })),
      iconButton("Move up", "moveUp", () => move(i, i - 1)),
      iconButton("Move down", "moveDown", () => move(i, i + 1)),
      remove,
    );
  }

  function render(): void {
    list.replaceChildren(...entries.map(row));
  }

  const add = buttonControl("Add command", () => {
    entries = [...entries, { name: "", command: "", ownWindow: false, shell: false }];
    render();
    list.querySelectorAll<HTMLElement>(".sw-cmd-name")[entries.length - 1]?.focus();
    status.textContent = "Fill in a name and a command line to save it.";
  });

  getCustomCommands().then((found) => {
    entries = found;
    render();
  }).catch((e: unknown) => {
    status.textContent = describeError(e);
  });

  return el("div", { class: "sw-cmd-editor" }, list, status, add);
}
