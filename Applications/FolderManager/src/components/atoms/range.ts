// Percent slider of the settings rows: previews while it moves and saves once, when the value is let go.
import { el } from "../dom";

export function rangeControl(label: string, value: number, min: number, onPreview: (value: number) => void, onChange: (value: number) => void): HTMLElement {
  const input = el("input", { type: "range", class: "sw-range", min: String(min), max: "100", step: "1", "aria-label": label });
  input.value = String(value);
  const shown = el("output", { class: "sw-range-value", "aria-hidden": "true" });
  const show = () => {
    shown.textContent = `${input.value}%`;
    input.setAttribute("aria-valuetext", `${input.value}%`);
  };
  show();
  input.addEventListener("input", () => {
    show();
    onPreview(Number(input.value));
  });
  input.addEventListener("change", () => onChange(Number(input.value)));
  // While a slider is held, the dialog around it fades out so the app behind it shows the preview.
  const peek = (on: boolean) => document.documentElement.classList.toggle("peeking", on);
  input.addEventListener("pointerdown", () => peek(true));
  for (const end of ["pointerup", "pointercancel", "blur"]) input.addEventListener(end, () => peek(false));
  return el("div", { class: "sw-range-box" }, input, shown);
}
