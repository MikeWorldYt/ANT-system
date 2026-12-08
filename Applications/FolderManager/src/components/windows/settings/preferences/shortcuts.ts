// Shortcuts page: shows the editable keys, records up to three combinations for each action and goes back to the defaults.
import { changeSetting } from "../../../../hooks/ops";
import { combosOf, conflictWith, defaultCombo, EDITABLE_SHORTCUTS, MAX_COMBOS, same } from "../../../../hooks/shortcuts";
import { state, type KeyCombo } from "../../../../services/store/state";
import { el } from "../../../dom";
import { buttonControl } from "../../../atoms/button";
import { guiIcon } from "../../../atoms/gui-icons";
import { actions } from "../../../molecules/button-row";
import type { RowHandle } from "../../../molecules/setting-row";
import type { SettingsPage } from "../page";
import { comboKeys } from "../../../../services/key-label";

const isModifierKey = (code: string) => /^(Control|Shift|Alt|Meta)/.test(code);

// Only one row listens at a time, or a single press would land in two actions.
let stopRecording: (() => void) | null = null;

function record(box: HTMLElement, row: RowHandle, take: (combo: KeyCombo) => string | null): void {
  stopRecording?.();
  const finish = (message = "") => {
    document.removeEventListener("keydown", onKey, true);
    stopRecording = null;
    row.describe(message);
  };
  const onKey = (ev: KeyboardEvent) => {
    if (!box.isConnected) return finish();
    if (isModifierKey(ev.code)) return;
    ev.preventDefault();
    ev.stopPropagation();
    if (ev.code === "Escape") return finish();
    const combo: KeyCombo = { code: ev.code, mod: ev.ctrlKey || ev.metaKey, alt: ev.altKey };
    if (ev.shiftKey || !(combo.mod || combo.alt)) return finish("Use Ctrl or Alt with a key, without Shift.");
    finish(take(combo) ?? "");
  };
  stopRecording = finish;
  row.describe("Press the new keys, or Escape to cancel.");
  document.addEventListener("keydown", onKey, true);
}

function comboEditor(id: string, label: string, row: RowHandle): HTMLElement {
  const box = actions();

  // Painted in place: refreshing the page would scroll it back to the top.
  async function save(combos: KeyCombo[]): Promise<void> {
    const { [id]: _replaced, ...others } = state.settings.shortcuts;
    const [first, ...more] = combos;
    if (!first) return;
    const isDefault = more.length === 0 && same(first, defaultCombo(id));
    await changeSetting("shortcuts", isDefault ? others : { ...others, [id]: more.length === 0 ? first : combos });
    paint();
    box.querySelector<HTMLElement>("button:last-of-type")?.focus();
  }

  // An index past the last combo adds one.
  const recordAt = (at: number) => record(box, row, (combo) => {
    const combos = combosOf(id);
    if (combos.some((c, i) => i !== at && same(c, combo))) return "This action already uses those keys.";
    const taken = conflictWith(combo, id);
    if (taken) return `Already used by ${taken}.`;
    combos[at] = combo;
    void save(combos);
    return null;
  });

  function chip(combo: KeyCombo, at: number, only: boolean): HTMLElement {
    const parts = comboKeys(combo);
    const name = parts.join("+");
    const change = el("button", { type: "button", class: "sw-keys", title: "Change", "aria-label": `Change ${name} for ${label}` }, ...parts.flatMap((part, i) => [...(i > 0 ? ["+"] : []), el("kbd", {}, part)]));
    change.addEventListener("click", () => recordAt(at));
    if (only) return el("span", { class: "sw-combo" }, change);
    const remove = el("button", { type: "button", class: "sw-combo-remove", title: "Remove", "aria-label": `Remove ${name} from ${label}` }, guiIcon("close"));
    remove.addEventListener("click", () => {
      stopRecording?.();
      void save(combosOf(id).filter((c) => !same(c, combo)));
    });
    return el("span", { class: "sw-combo" }, change, remove);
  }

  function paint(): void {
    const combos = combosOf(id);
    const add = buttonControl("Add", () => recordAt(combos.length));
    add.setAttribute("aria-label", `Add keys for ${label}`);
    box.replaceChildren(...combos.map((c, i) => chip(c, i, combos.length === 1)), ...(combos.length < MAX_COMBOS ? [add] : []));
  }

  paint();
  return box;
}

export const shortcutsPage: SettingsPage = {
  id: "shortcuts",
  group: "Preferences",
  title: "Shortcuts",
  icon: "pageShortcuts",
  rows: (ctx) => [
    ...EDITABLE_SHORTCUTS.map((s) => ({
      title: s.label,
      control: (row: RowHandle) => comboEditor(s.id, s.label, row),
    })),
    {
      title: "Reset shortcuts",
      description: "Go back to the shortcuts ANT ships with",
      control: () => buttonControl("Reset", () => void changeSetting("shortcuts", {}).then(ctx.refresh), "danger"),
    },
  ],
};
