// The address bar as the Advanced Search box: the same filter chips and completions, and Enter runs the search.
import { el } from "../../dom";
import { attachFilterSuggest } from "../../molecules/filter-suggest";
import { searchTerm } from "../../../services/store/advanced-search";

export function attachBarSearch(path: HTMLElement, input: HTMLInputElement, run: (query: string) => void, leave: () => void): () => void {
  const list = el("ul", { class: "path-suggest", id: "path-filter-suggest", role: "listbox", "aria-label": "Filter suggestions" });
  list.hidden = true;
  path.after(list);
  list.style.left = `${path.offsetLeft}px`;
  list.style.top = `${path.offsetTop + path.offsetHeight + 4}px`;
  list.style.width = `${path.offsetWidth}px`;
  list.style.setProperty("--avail", `${window.innerHeight - path.getBoundingClientRect().bottom - 8}px`);
  input.setAttribute("role", "combobox");
  input.setAttribute("aria-expanded", "false");
  input.setAttribute("aria-controls", "path-filter-suggest");
  input.setAttribute("aria-autocomplete", "list");
  const filters = attachFilterSuggest(path, input, list);
  filters.set(searchTerm());
  // The filter handlers above run first and mark the keys they used.
  input.addEventListener("keydown", (ev) => {
    if (ev.defaultPrevented) return;
    if (ev.key === "Enter" && !filters.pending()) {
      ev.preventDefault();
      run(filters.query());
    } else if (ev.key === "Escape") {
      ev.stopPropagation();
      leave();
    }
  });
  return () => {
    list.remove();
    path.querySelectorAll(".filter-ghost, .search-chip").forEach((n) => n.remove());
  };
}
