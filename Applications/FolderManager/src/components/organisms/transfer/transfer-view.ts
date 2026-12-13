// A transfer card's elements: a compact header, route, bar and footer, and the details (graph, stats, current file) shown on demand.
import { el } from "../../dom";
import { transferChart } from "./transfer-chart";

function stat(label: string, extra = false): [HTMLElement, HTMLElement, HTMLElement] {
  const value = el("strong", { class: "transfer-stat-value" }, "-");
  const name = el("span", { class: "transfer-stat-label" }, label);
  return [el("div", { class: extra ? "transfer-stat extra" : "transfer-stat" }, name, value), value, name];
}

export function transferView(job: number) {
  const detailsId = `transfer-details-${job}`;
  const chart = transferChart();
  const title = el("h2", { class: "transfer-title" });
  const percent = el("span", { class: "transfer-percent" });
  const route = el("p", { class: "transfer-route" });
  const bar = el("progress", { class: "transfer-progress", max: "100", value: "0", "aria-label": "Transfer progress" }) as HTMLProgressElement;
  const [current, currentValue] = stat("Current");
  const [peak, peakValue] = stat("Peak", true);
  const [total, totalValue] = stat("Total");
  const [files, filesValue, filesLabel] = stat("Files", true);
  const name = el("p", { class: "transfer-current" });
  const legend = el("div", { class: "transfer-legend" }, el("span", { class: "legend-bars" }, "Data"), el("span", { class: "legend-line" }, "Files"));
  const details = el(
    "div",
    { class: "transfer-details", id: detailsId, hidden: "" },
    el("div", { class: "transfer-graph", "data-tauri-drag-region": "" }, chart.element, legend),
    el("div", { class: "transfer-stats" }, current, peak, total, files),
    name,
  );
  const eta = el("span", { class: "transfer-eta" });
  const toggle = el("button", { type: "button", class: "transfer-btn", "aria-expanded": "false", "aria-controls": detailsId }, "Details");
  const pause = el("button", { type: "button", class: "transfer-btn" }, "Pause");
  const cancel = el("button", { type: "button", class: "transfer-btn danger" }, "Cancel");
  // Last in the tab order, though drawn in the header.
  const corner = el("button", { type: "button", class: "transfer-icon-btn minimize", "aria-label": "Minimize", title: "Minimize" });
  const live = el("div", { class: "sr-only", role: "status", "aria-live": "polite" });
  const panel = el(
    "section",
    { class: "transfer-panel", role: "region", "aria-label": "File transfer" },
    el("header", { class: "transfer-head", "data-tauri-drag-region": "" }, title, percent),
    route,
    bar,
    details,
    el("footer", { class: "transfer-foot" }, eta, el("div", { class: "transfer-actions" }, toggle, pause, cancel)),
    corner,
    live,
  );
  return { panel, chart, title, percent, route, bar, details, currentValue, peakValue, totalValue, filesValue, filesLabel, name, eta, toggle, pause, cancel, corner, live };
}

export type TransferView = ReturnType<typeof transferView>;
