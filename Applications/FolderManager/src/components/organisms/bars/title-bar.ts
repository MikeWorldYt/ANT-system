// The main and Properties windows draw their own title bar: the native frame's invisible resize borders caught the Blur effect as a halo around the window.
import { getCurrentWindow, type Window } from "@tauri-apps/api/window";
import antLogo from "../../../assets/ant-logo.svg";
import { el } from "../../dom";
import { onWindowTitle } from "../../../services/ipc/events";
import { reportError } from "./status-line";

type ResizeDirection = Parameters<Window["startResizeDragging"]>[0];

// The native resize strip is only a few pixels wide, so the corners get a larger grip on top of it.
const CORNERS: [string, ResizeDirection][] = [
  ["nw", "NorthWest"],
  ["ne", "NorthEast"],
  ["sw", "SouthWest"],
  ["se", "SouthEast"],
];

const warn = (label: string) => (e: unknown) => reportError("warning", e, label);

function captionButton(kind: string, label: string, action: () => Promise<void>): HTMLButtonElement {
  const button = el("button", { type: "button", class: `caption-btn ${kind}`, title: label, "aria-label": label });
  button.addEventListener("click", () => void action().catch(warn(label)));
  return button;
}

function cornerGrips(win: Window): HTMLElement[] {
  return CORNERS.map(([corner, direction]) => {
    const grip = el("div", { class: `resize-grip ${corner}`, "aria-hidden": "true" });
    grip.addEventListener("mousedown", (ev) => {
      if (ev.button !== 0) return;
      ev.preventDefault();
      void win.startResizeDragging(direction).catch(warn("Resize"));
    });
    return grip;
  });
}

// A fixed-size window gets neither the maximize button nor the corner grips.
export function createTitleBar(resizable = true): HTMLElement[] {
  const win = getCurrentWindow();
  const title = el("span", { class: "title-text" });
  const maximize = captionButton("maximize", "Maximize", () => win.toggleMaximize());
  const buttons = [captionButton("minimize", "Minimize", () => win.minimize()), ...(resizable ? [maximize] : []), captionButton("close", "Close", () => win.close())];
  // "deep" lets the icon and the title drag too; the buttons are clickable, so Tauri leaves them out.
  const bar = el(
    "header",
    { class: "title-bar", "data-tauri-drag-region": "deep" },
    el("img", { class: "title-icon", src: antLogo, alt: "" }),
    title,
    el("div", { class: "caption-buttons" }, ...buttons),
  );
  const setTitle = (text: string) => (title.textContent = text);
  win.title().then(setTitle).catch(warn("Window title"));
  win.onFocusChanged(({ payload }) => bar.classList.toggle("inactive", !payload)).catch(warn("Window focus"));
  if (!resizable) return [bar];
  const syncMaximized = () =>
    win
      .isMaximized()
      .then((max) => {
        const label = max ? "Restore down" : "Maximize";
        bar.classList.toggle("maximized", max);
        maximize.setAttribute("aria-label", label);
        maximize.title = label;
      })
      .catch(warn("Window state"));
  onWindowTitle(setTitle).catch(warn("Window title"));
  void syncMaximized();
  win.onResized(() => void syncMaximized()).catch(warn("Window state"));
  return [bar, ...cornerGrips(win)];
}
