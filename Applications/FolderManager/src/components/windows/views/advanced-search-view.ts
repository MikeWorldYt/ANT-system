// The Advanced Search box: centered while nothing was searched, then a bar above the views, which list what it found.
import { el } from "../../dom";
import { textButton } from "../../atoms/button";
import { textInput } from "../../atoms/text-input";
import { attachFilterSuggest } from "../../molecules/filter-suggest";
import { createFilterHelp } from "../../molecules/filter-help";
import { currentSearch, searching, searchTerm, togglePause } from "../../../services/store/advanced-search";
import { runSearch } from "../../../hooks/advanced-search";
import { state } from "../../../services/store/state";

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
  // A picked `in:` chip narrows the folder examples to what is inside it.
  const help = createFilterHelp((key, value) => filters.insert(key, value), () => /(?:^|\s)in:"\/([^"]*)"/.exec(filters.query())?.[1]);
  const element = el("section", { class: "adv-search", "aria-label": "Advanced search", hidden: "" }, form, help.element);
  let shown = false;
  let boxTerm = "";
  let helpShown = false;

  form.addEventListener("submit", (ev) => {
    ev.preventDefault();
    if (filters.pending()) return;
    if (runSearch(filters.query())) boxTerm = searchTerm();
  });

  function render(): void {
    const open = state.virtual === "search";
    element.hidden = !open;
    const opening = open && !shown;
    shown = open;
    if (!open) {
      helpShown = false;
      return;
    }
    element.classList.toggle("start", !searchTerm());
    const helping = !searchTerm();
    help.element.hidden = !helping;
    if (helping && !helpShown) help.refresh();
    helpShown = helping;
    const job = currentSearch();
    pause.hidden = !searching();
    pause.textContent = job.paused ? "Resume" : "Pause";
    pause.setAttribute("aria-pressed", String(job.paused));
    status.textContent = !searching() ? "" : job.paused ? "Paused" : "Searching the whole storage…";
    // A search run from the address bar, or another tab's, shows in the box.
    if (searchTerm() !== boxTerm) {
      boxTerm = searchTerm();
      filters.set(boxTerm);
    }
    if (opening) input.focus();
  }

  return { element, render };
}
