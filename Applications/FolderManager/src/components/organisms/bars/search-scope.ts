// The folder chip of the search box: the bar searches inside the folder on screen until the chip is removed.
import { findNode, state } from "../../../services/store/state";
import { armFilter, clearFilter, currentFilter, setFilterQuery } from "../../../services/store/scope-filter";
import { runScopeFilter } from "../../../hooks/scope-filter";
import type { Chip } from "../../molecules/search-chips";

export function createSearchScope(chips: Chip[], input: HTMLInputElement, redraw: () => void) {
  const chip = (): Chip | undefined => chips.find((c) => c.scope);
  const remove = (): void => {
    const at = chips.findIndex((c) => c.scope);
    if (at >= 0) chips.splice(at, 1);
  };
  return {
    has: (): boolean => chip() !== undefined,
    // Focusing the empty box inside a folder offers that folder; the storage root and virtual lists have none.
    arm(): void {
      const key = state.shownNow;
      if (chip() || typeof key !== "string" || key === "" || key.startsWith("::") || state.virtual !== null || input.value.trim() !== "" || chips.length > 0) return;
      const folder = findNode(key.split("/"));
      if (!folder || folder.file) return;
      chips.unshift({ key: "in", value: key, label: folder.name, scope: true });
      armFilter(key);
      redraw();
    },
    // A pasted `in:` takes over the folder the chip searches in; false when there is no chip or no such folder.
    retarget(value: string): boolean {
      const mine = chip();
      const folder = findNode(value.split("/"));
      if (!mine || !folder || folder.file) return false;
      mine.value = value;
      mine.label = folder.name;
      armFilter(value);
      redraw();
      return true;
    },
    // A filter turned back into text and closed again puts the chip back when it names a folder.
    adopt(value: string): boolean {
      const folder = findNode(value.split("/"));
      if (chip() || !folder || folder.file) return false;
      chips.unshift({ key: "in", value, label: folder.name, scope: true });
      armFilter(value);
      redraw();
      return true;
    },
    // The words after the chip filter the folder; true when the box is in this mode.
    update(): boolean {
      if (!chip()) {
        if (currentFilter()) clearFilter(true);
        return false;
      }
      if (currentFilter()?.query !== input.value) setFilterQuery(input.value);
      void runScopeFilter();
      return true;
    },
    // Each key shows at once that the folder gives way to hits, before the debounced search brings them.
    typed(): void {
      if (chip()) setFilterQuery(input.value);
    },
    // Leaving the box with nothing typed takes the chip back, so the folder stays as it was.
    leave(): void {
      if (!chip() || input.value.trim() !== "") return;
      remove();
      clearFilter();
      redraw();
    },
    // Erases the search: the chip, the words and the hits, and the folder's contents come back.
    drop(): void {
      remove();
      input.value = "";
      clearFilter(true);
      redraw();
    },
    // The store decides which filter the tab on screen has, so a tab switch or a move to another folder updates the box.
    follow(): void {
      const filter = currentFilter();
      const mine = chip();
      if (mine && filter?.scope === mine.value) {
        if (input.value !== filter.query) input.value = filter.query;
        return;
      }
      if (!mine && !filter) return;
      remove();
      if (filter) {
        chips.unshift({ key: "in", value: filter.scope, label: filter.scope.split("/").pop() ?? filter.scope, scope: true });
        input.value = filter.query;
      } else input.value = "";
      redraw();
    },
  };
}
