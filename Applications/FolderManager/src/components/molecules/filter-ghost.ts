// Inline completion of filter names: a word that starts one shows the rest faintly after the caret, as chat apps do; Tab, Enter or → writes it.
import { el } from "../dom";
import { filterNames } from "./filter-options";

export interface FilterGhost {
  pending(): boolean;
  hide(): void;
  update(): void;
}

// Attach before the input's own keydown handlers, so an accepted completion never reaches them.
export function attachFilterGhost(field: HTMLElement, input: HTMLInputElement, keys: readonly string[] | null, onAccept: () => void): FilterGhost {
  const ghost = el("span", { class: "filter-ghost", "aria-hidden": "true" });
  field.append(ghost);
  let rest = "";
  const ruler = document.createElement("canvas").getContext("2d");

  function update(): void {
    const m = input.selectionStart === input.value.length ? /(?:^|\s)([A-Za-z]+)$/.exec(input.value) : null;
    const word = m?.[1] ?? "";
    const name = m ? filterNames(word).find((s) => keys === null || keys.includes(s.value)) : undefined;
    rest = name ? `${name.value.slice(word.length)}:` : "";
    ghost.textContent = rest;
    if (!rest || !ruler) return;
    const style = getComputedStyle(input);
    ruler.font = style.font;
    ghost.style.left = `${input.offsetLeft + parseFloat(style.paddingLeft) + ruler.measureText(input.value).width - input.scrollLeft - (input.parentElement?.scrollLeft ?? 0)}px`;
  }

  const hide = (): void => void (ghost.textContent = rest = "");

  input.addEventListener("input", update);
  input.addEventListener("blur", hide);
  input.addEventListener("keydown", (ev) => {
    if (!rest || ev.shiftKey || !["Tab", "Enter", "ArrowRight"].includes(ev.key)) return;
    ev.preventDefault();
    ev.stopImmediatePropagation();
    input.value += rest;
    update();
    onAccept();
  });
  return { pending: () => rest !== "", hide, update };
}
