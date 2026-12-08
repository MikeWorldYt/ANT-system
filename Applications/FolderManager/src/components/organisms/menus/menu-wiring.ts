// Pointer and keyboard behaviour of a context menu and its flyouts, shared by the in-window menu and the popup window.
import { focusInitial, rove, roveRow, type Submenu } from "../../molecules/menu";

export interface MenuShape {
  menu: HTMLElement;
  items: HTMLButtonElement[];
  subs: Submenu[];
  quick: HTMLButtonElement[];
}

// Returns the test for a node inside the menu or one of its flyouts.
export function wireMenu({ menu, items, subs, quick }: MenuShape, close: () => void): (t: Node | null) => boolean {
  const flyouts = subs.map((s) => s.flyout);
  const inMenu = (t: Node | null) => t !== null && (menu.contains(t) || flyouts.some((f) => f.contains(t)));
  const closeSubs = () => subs.filter((s) => !s.element.contains(document.activeElement) && !s.flyout.contains(document.activeElement)).forEach((s) => s.close());
  // Crossing from the menu into a flyout, now a sibling, must not count as leaving.
  const leave = (ev: MouseEvent) => {
    if (!inMenu(ev.relatedTarget as Node | null)) closeSubs();
  };
  [...quick, ...items].forEach((item) => item.addEventListener("mouseenter", closeSubs));
  subs.forEach((s) => s.trigger.addEventListener("mouseenter", s.open));
  [menu, ...flyouts].forEach((m) => m.addEventListener("mouseleave", leave));
  // Up and Down treat the quick row as one stop, the button last focused there.
  let rowStop = quick[0];
  quick.forEach((q) => q.addEventListener("focus", () => (rowStop = q)));

  const onKey = (ev: KeyboardEvent) => {
    if (ev.key !== "Tab") {
      const inside = subs.find((s) => s.flyout.contains(document.activeElement));
      if (inside) {
        inside.onKey(ev);
        return;
      }
      const current = subs.find((s) => s.trigger === document.activeElement);
      if (current && (ev.key === "ArrowRight" || ev.key === "Enter" || ev.key === " ")) {
        current.open();
        focusInitial(current.choices);
      } else if (ev.key !== "Escape" && !roveRow(quick, ev) && !rove(rowStop ? [rowStop, ...items] : items, ev)) return;
    }
    if (ev.key === "Tab" || ev.key === "Escape") close();
    ev.preventDefault();
    ev.stopPropagation();
  };
  [menu, ...flyouts].forEach((m) => m.addEventListener("keydown", onKey));
  return inMenu;
}
