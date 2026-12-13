// Ctrl+A in the search box takes the chips with the text, so the whole query can be copied, cut or erased at once.
import { reportError } from "./status-line";
import type { Chip } from "../../molecules/search-chips";

interface Parts {
  field: HTMLElement;
  input: HTMLInputElement;
  chips: Chip[];
  query: () => string;
  erase: () => void;
}

export function createSelectAll({ field, input, chips, query, erase }: Parts) {
  let on = false;
  const paint = (selected: boolean): void => field.querySelectorAll(".search-chip").forEach((c) => c.classList.toggle("selected", selected));
  const reset = (): void => {
    if (!on) return;
    on = false;
    paint(false);
  };
  const copy = (): void => void navigator.clipboard.writeText(query()).catch((e: unknown) => reportError("warning", e, "Copy search"));
  field.addEventListener("pointerdown", reset);
  input.addEventListener("blur", reset);
  // True when the key was taken here.
  function key(ev: KeyboardEvent): boolean {
    const mod = ev.ctrlKey || ev.metaKey;
    if (mod && !ev.altKey && ev.key.toLowerCase() === "a" && chips.length > 0) {
      on = true;
      paint(true);
      input.select();
      return true;
    }
    if (!on) return false;
    if (mod && !ev.altKey && ["c", "x"].includes(ev.key.toLowerCase())) {
      copy();
      if (ev.key.toLowerCase() === "x") erase();
      return true;
    }
    if (ev.key === "Backspace" || ev.key === "Delete") {
      erase();
      return true;
    }
    if (ev.key === "Escape" || ev.key.startsWith("Arrow") || ev.key === "Home" || ev.key === "End") {
      reset();
      return ev.key === "Escape";
    }
    // A typed character replaces everything, the way it replaces a selected text.
    if (ev.key.length === 1 && !mod) erase();
    else if (!mod) reset();
    return false;
  }
  return { key, reset, erase, active: (): boolean => on };
}
