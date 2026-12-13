// Graph cannot show search hits, so a search in a folder moves the tab off it and puts it back when the search ends.
import { currentFilter, type ScopeFilter } from "../services/store/scope-filter";
import { state } from "../services/store/state";

interface Views {
  current(): { id: string };
  switchTo(id: string): void;
}

const moved = new Set<ScopeFilter>();

export function followFilterView(views: Views): void {
  for (const filter of moved) {
    if (!filter.ended && filter.terms.length > 0) continue;
    moved.delete(filter);
    const swap = filter.swap;
    filter.swap = null;
    // A view picked by hand in the meantime stays.
    if (swap && views.current().id === swap.set) views.switchTo(swap.before);
  }
  const filter = currentFilter();
  if (!filter || filter.terms.length === 0 || filter.swap || views.current().id !== "graph") return;
  const preferred = state.settings.startView;
  const set = preferred === "continue" || preferred === "graph" ? "grid" : preferred;
  filter.swap = { before: "graph", set };
  moved.add(filter);
  views.switchTo(set);
}
