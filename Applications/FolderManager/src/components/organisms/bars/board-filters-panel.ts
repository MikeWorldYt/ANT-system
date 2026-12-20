// Side-panel section of the board: Category, Owner, Status and Tag as checkbox groups that filter the cards at once.
import { el } from "../../dom";
import { guiIcon } from "../../atoms/gui-icons";
import { checkbox, radio } from "../../atoms/checkbox";
import { boardCategory, notify, setBoardCategory } from "../../../services/store/state";
import { boardCategories, boardPool, virtualNodes } from "../../../services/store/virtual";
import { boardFilters, facetValues, filterCount, NO_OWNER, toggleFilter, type FilterKey } from "../../../services/store/board-filter";
import { statusLabel, tagLabel } from "../../../services/store/node-info";
import type { WkbStatus } from "../../../services/ipc/types";

type GroupKey = FilterKey | "category";

const TITLES: Record<GroupKey, string> = { category: "Category", owner: "Owner", status: "Status", tag: "Tag" };
export const valueLabel = (key: FilterKey, v: string): string => (key === "owner" ? (v === NO_OWNER ? "No owner" : v) : key === "status" ? statusLabel(v as WkbStatus) : tagLabel(v));

interface Group {
  body: HTMLElement;
  key: string;
  inputs: HTMLInputElement[];
}

export function createBoardFiltersPanel(): { element: HTMLElement; render(): void } {
  const groups = new Map<GroupKey, Group>();
  const summary = el("p", { class: "board-facet-summary", "aria-live": "polite" });
  const wraps = (Object.keys(TITLES) as GroupKey[]).map((id) => {
    const body = el("div", { class: "board-facet-list" });
    groups.set(id, { body, key: "", inputs: [] });
    body.setAttribute("role", "group");
    body.setAttribute("aria-labelledby", `board-facet-${id}`);
    return el("details", { class: "board-facet", open: "" }, el("summary", { id: `board-facet-${id}`, class: "board-facet-head" }, TITLES[id], guiIcon("chevronDown")), body);
  });
  const element = el("section", { class: "side-section", "aria-labelledby": "board-filters-title" }, el("h3", { id: "board-filters-title", class: "side-label" }, "Filters"), summary, ...wraps);

  // A group is rebuilt only when its values change, so the box that was clicked keeps its focus.
  function sync(id: GroupKey, values: string[], label: (v: string) => string, isOn: (v: string) => boolean, pick: (v: string) => void, single = false): void {
    const g = groups.get(id);
    if (!g) return;
    const key = values.join("\n");
    if (key !== g.key) {
      g.key = key;
      g.inputs = values.map((v) => {
        const input = single ? radio({ name: "board-category", value: v }) : checkbox({ value: v });
        input.addEventListener("change", () => {
          pick(v);
          notify();
        });
        return input;
      });
      g.body.replaceChildren(...g.inputs.map((input, i) => el("label", { class: "side-category" }, input, label(values[i] ?? ""))));
    }
    g.inputs.forEach((input, i) => { input.checked = isOn(values[i] ?? ""); });
  }

  function render(): void {
    const pool = boardPool();
    const f = boardFilters();
    const current = boardCategory();
    sync("category", ["", ...boardCategories()], (v) => v || "All", (v) => v === (current ?? ""), (v) => setBoardCategory(v === "" ? null : v), true);
    for (const key of ["owner", "status", "tag"] as FilterKey[]) {
      // A picked value stays listed even when the other filters no longer show it, so it can be unpicked.
      const values = [...new Set([...facetValues(pool, key), ...f[key]])];
      sync(key, values, (v) => valueLabel(key, v), (v) => f[key].has(v), (v) => toggleFilter(key, v));
    }
    const active = filterCount(f) + (current === null ? 0 : 1);
    summary.textContent = `${active} ${active === 1 ? "filter" : "filters"} active · ${virtualNodes().length} ${virtualNodes().length === 1 ? "card" : "cards"}`;
  }

  return { element, render };
}
