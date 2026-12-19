// Tiny element factory so modules build DOM without innerHTML, plus the attribute habits every control shares.
export function el<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  attrs: Record<string, string> = {},
  ...kids: (Node | string)[]
): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) node.setAttribute(k, v);
  node.append(...kids);
  return node;
}

// aria-disabled keeps a control focusable, so its handlers check this instead of the disabled property.
export const isDisabled = (node: Element): boolean => node.getAttribute("aria-disabled") === "true";

export const setDisabled = (node: Element, disabled: boolean): void => node.setAttribute("aria-disabled", String(disabled));

// Controls inside a row keep their clicks, so the row neither selects, opens nor starts a drag under them.
export function keepClicks(node: Element): void {
  for (const type of ["click", "dblclick", "pointerdown"]) node.addEventListener(type, (ev) => ev.stopPropagation());
}

export const TIP_DELAY_MS = 400;

export function hideTipOn(hide: () => void): void {
  document.addEventListener("focusout", hide);
  for (const type of ["pointerdown", "keydown", "scroll"]) document.addEventListener(type, hide, true);
  document.documentElement.addEventListener("mouseleave", hide);
}

// Below the target when it fits, else above; kept 4px inside the viewport.
export function tipSpot(r: DOMRect, t: DOMRect, vw: number, vh: number): { top: number; left: number } {
  const gap = 6;
  const top = r.bottom + gap + t.height <= vh ? r.bottom + gap : r.top - gap - t.height;
  return { top: Math.max(4, top), left: Math.min(Math.max(4, r.left + r.width / 2 - t.width / 2), vw - t.width - 4) };
}
