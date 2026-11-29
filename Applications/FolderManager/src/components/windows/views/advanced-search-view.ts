// The Advanced Search box: centered while nothing was searched, then a bar above the views, which list what it found.
import { el } from "../../dom";
import { textButton } from "../../atoms/button";
import { textInput } from "../../atoms/text-input";
import { attachFilterSuggest } from "../../molecules/filter-suggest";
import { currentSearch, searching, searchTerm, setSearchTerm, togglePause } from "../../../services/store/advanced-search";
import { startSearch } from "../../../hooks/advanced-search";
import { notify, state } from "../../../services/store/state";

export function createAdvancedSearchView(): { element: HTMLElement; render(): void } {
  const input = textInput({ class: "adv-input", placeholder: "Search folders and files", "aria-label": "Advanced search", title: "Filters: in: exclude: ext: kind: type: size: modified: created: name: depth: status: owner:", role: "combobox", "aria-expanded": "false", "aria-controls": "adv-suggest", "aria-autocomplete": "list" });
  const field = el("div", { class: "adv-field" }, input);
  const list = el("ul", { class: "search-results adv-suggest", id: "adv-suggest", role: "listbox", "aria-label": "Filter suggestions" });
  const filters = attachFilterSuggest(field, input, list);
  const submit = textButton("Search", "adv-submit");
  submit.type = "submit";
  const pause = textButton("Pause", "adv-pause");
  pause.addEventListener("click", () => {
    togglePause(currentSearch());
    render();
  });
  const status = el("span", { class: "adv-status", role: "status" });
  const form = el("form", { class: "adv-form", role: "search" }, el("div", { class: "adv-box" }, field, list), submit, pause, status);
  const element = el("section", { class: "adv-search", "aria-label": "Advanced search", hidden: "" }, form);
  let shown = false;

  form.addEventListener("submit", (ev) => {
    ev.preventDefault();
    if (filters.pending()) return;
    const job = setSearchTerm(filters.query());
    if (!job.term) return;
    startSearch(job);
    state.virtualKeys = [];
    notify();
  });

  function render(): void {
    const open = state.virtual === "search";
    element.hidden = !open;
    const opening = open && !shown;
    shown = open;
    if (!open) return;
    element.classList.toggle("start", !searchTerm());
    const job = currentSearch();
    pause.hidden = !searching();
    pause.textContent = job.paused ? "Resume" : "Pause";
    pause.setAttribute("aria-pressed", String(job.paused));
    status.textContent = !searching() ? "" : job.paused ? "Paused" : "Searching the whole storage…";
    if (opening) {
      filters.set(searchTerm());
      input.focus();
    }
  }

  return { element, render };
}
