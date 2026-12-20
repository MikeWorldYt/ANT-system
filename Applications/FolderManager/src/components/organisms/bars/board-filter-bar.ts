// Chips row over the board columns: a summary of the active filters, each removable, with Clear.
import { el } from "../../dom";
import { boardCategory, notify, setBoardCategory } from "../../../services/store/state";
import { boardFilters, filterCount, resetBoardFilters, toggleFilter, type FilterKey } from "../../../services/store/board-filter";
import { valueLabel } from "./board-filters-panel";

const TITLES: Record<FilterKey, string> = { owner: "Owner", status: "Status", tag: "Tag" };

const chips = el("ul", { class: "board-chips", "aria-label": "Active filters" });
const clear = el("button", { type: "button", class: "board-clear" }, "Clear");
export const filterChips = el("div", { class: "board-toolbar" }, chips, clear);

clear.addEventListener("click", () => {
  resetBoardFilters();
  setBoardCategory(null);
  notify();
});

function chip(text: string, remove: () => void): HTMLElement {
  const x = el("button", { type: "button", class: "board-chip-x", "aria-label": `Remove filter ${text}` }, "×");
  x.addEventListener("click", () => {
    remove();
    notify();
  });
  return el("li", { class: "board-chip" }, text, x);
}

export function renderBoardFilter(): void {
  const f = boardFilters();
  const category = boardCategory();
  const items = (Object.keys(TITLES) as FilterKey[]).flatMap((key) => [...f[key]].map((v) => chip(`${TITLES[key]}: ${valueLabel(key, v)}`, () => toggleFilter(key, v))));
  if (category !== null) items.unshift(chip(`Category: ${category}`, () => setBoardCategory(null)));
  chips.replaceChildren(...items);
  filterChips.hidden = filterCount(f) === 0 && category === null;
}
