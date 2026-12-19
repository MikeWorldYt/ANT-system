// Keeps the caret of the search box in view inside the strip it scrolls with its chips.
import { el } from "../../dom";

export function createSearchStrip(input: HTMLInputElement): HTMLElement {
  const strip = el("div", { class: "search-strip" }, input);
  const ruler = document.createElement("canvas").getContext("2d");
  const follow = (): void => {
    if (document.activeElement !== input || !ruler) return;
    // At the very start the chips come back into view with it.
    if ((input.selectionStart ?? 0) === 0) {
      strip.scrollLeft = 0;
      return;
    }
    const style = getComputedStyle(input);
    ruler.font = style.font;
    const caret = input.offsetLeft + parseFloat(style.paddingLeft) + ruler.measureText(input.value.slice(0, input.selectionStart ?? 0)).width;
    const margin = 12;
    if (caret < strip.scrollLeft + margin) strip.scrollLeft = Math.max(0, caret - margin);
    else if (caret > strip.scrollLeft + strip.clientWidth - margin) strip.scrollLeft = caret - strip.clientWidth + margin;
  };
  document.addEventListener("selectionchange", follow);
  input.addEventListener("input", () => void (strip.scrollLeft = strip.scrollWidth));
  return strip;
}
