// Puts the theme, accent color, text size and window transparency from the settings onto the page.
import { applySettings, state, type AccentId, type Settings, type TextSize, type WindowEffect } from "../services/store/state";
import { isHexColor } from "../services/store/hex-color";
import { setIconColor } from "../components/atoms/icons";
import { reportError } from "../components/organisms/bars/status-line";
import { getSettings, setWindowEffect } from "../services/ipc/api";
import { onAppearance, shareAppearance } from "../services/ipc/events";
import { syncFrameMask } from "./frame-mask";

export const ACCENTS: { value: AccentId; label: string; color: string }[] = [
  { value: "green", label: "Green", color: "#00b386" },
  { value: "blue", label: "Blue", color: "#4f8cff" },
  { value: "purple", label: "Purple", color: "#a06cff" },
  { value: "coral", label: "Coral", color: "#ef7a5c" },
  { value: "gold", label: "Gold", color: "#e5b93c" },
];

export const accentColor = (value: string): string | undefined => (isHexColor(value) ? value : ACCENTS.find((a) => a.value === value)?.color);

type Rgb = [number, number, number];
const toRgb = (hex: string): Rgb => {
  const n = parseInt(hex.trim().replace("#", ""), 16);
  return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
};
const toHex = (c: Rgb) => `#${c.map((v) => Math.round(v).toString(16).padStart(2, "0")).join("")}`;
const luminance = (c: Rgb) => {
  const [r, g, b] = c.map((v) => (v / 255 <= 0.03928 ? v / 255 / 12.92 : ((v / 255 + 0.055) / 1.055) ** 2.4));
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
};
const contrast = (a: Rgb, b: Rgb) => {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (hi + 0.05) / (lo + 0.05);
};

// The accent doubles as text on every surface, so it is darkened (light theme) or lightened (dark theme) until it reaches WCAG AA 4.5:1.
// Cached because applyAppearance runs on every state change and reading computed styles forces a style recalc.
const readableCache = new Map<string, string>();
function readableAccent(color: string, light: boolean): string {
  const key = `${color}|${light}`;
  const hit = readableCache.get(key);
  if (hit) return hit;
  const css = getComputedStyle(document.documentElement);
  const surfaces = ["--bg-solid", "--tree-solid", "--input-bg", "--field-bg"].map((v) => toRgb(css.getPropertyValue(v)));
  const target: Rgb = light ? [0, 0, 0] : [255, 255, 255];
  let c = toRgb(color);
  for (let step = 0; step < 20 && surfaces.some((s) => contrast(c, s) < 4.5); step++) c = c.map((v, i) => v + (target[i] - v) * 0.08) as Rgb;
  const out = toHex(c);
  readableCache.set(key, out);
  return out;
}

const inkCache = new Map<boolean, string>();
function themeInk(light: boolean): string {
  const ink = inkCache.get(light) ?? getComputedStyle(document.documentElement).getPropertyValue("--text").trim();
  inkCache.set(light, ink);
  return ink;
}

const onColor = (color: string) => (contrast(toRgb(color), toRgb("#202020")) >= contrast(toRgb(color), toRgb("#ffffff")) ? "#202020" : "#ffffff");

const lightQuery = matchMedia("(prefers-color-scheme: light)");
lightQuery.addEventListener("change", () => {
  if (state.settings.theme === "system") applyAppearance();
});

// The whole interface is scaled, because most sizes in the stylesheet are fixed points.
const TEXT_ZOOM: Record<TextSize, string> = { small: "1", medium: "1.1", large: "1.25" };

export const textZoom = (): number => Number(TEXT_ZOOM[state.settings.textSize]);

type Look = Pick<Settings, "theme" | "accent" | "iconColor" | "textSize" | "transparency" | "panelOpacity" | "windowEffect">;

// Only the window that edits the settings shares its look; a follower applying it must not echo it back.
let following = false;
let sharedLook = "";
function share(look: Look): void {
  if (following) return;
  const key = JSON.stringify(look);
  if (key === sharedLook) return;
  sharedLook = key;
  shareAppearance(look).catch((e) => reportError("warning", e, "Window appearance"));
}

// A secondary window takes the saved look, then every change the main window shows, unsaved slider moves included.
export async function followAppearance(onTextSize: () => void): Promise<void> {
  following = true;
  let live = false;
  await onAppearance<Look>((look) => {
    live = true;
    const resized = look.textSize !== state.settings.textSize;
    Object.assign(state.settings, look);
    applyAppearance();
    if (resized) onTextSize();
  });
  const saved = await getSettings();
  // A look that arrived during the read is newer than the saved one.
  if (live) return;
  applySettings(saved);
  applyAppearance();
}

// The OS effect is a native call, so it is sent only when the wanted effect changes; the window starts without one.
let appliedEffect: WindowEffect = "none";
function syncWindowEffect(effect: WindowEffect): void {
  if (effect === appliedEffect) return;
  appliedEffect = effect;
  setWindowEffect(effect).catch((e) => reportError("warning", e, "Window effect"));
}

// The frame fill is cut out under the workspaces, so each surface paints straight over the desktop: workspaces show t, frame and panels t * (1 - panel opacity).
function applyTransparency(root: HTMLElement, transparency: number, panelOpacity: number, effect: WindowEffect): void {
  const t = transparency / 100;
  const open = 1 - panelOpacity / 100;
  const pct = (alpha: number) => `${Math.round(alpha * 1000) / 10}%`;
  root.style.setProperty("--surface-a", pct(1 - t));
  root.style.setProperty("--panel-a", pct(1 - t * open));
  // Menus and dialogs lie over the app's own text, so they keep enough cover to stay readable.
  const overlay = Math.max(0.8, 1 - t * open);
  root.style.setProperty("--overlay-a", pct(overlay));
  // Dialogs keep the 78% they show at 0% transparency as their share of the overlay cover.
  root.style.setProperty("--dialog-a", pct(overlay * 0.78));
  root.classList.toggle("see-through", t > 0);
  syncFrameMask(t > 0);
  syncWindowEffect(t > 0 ? effect : "none");
}

export function applyAppearance(): void {
  const root = document.documentElement;
  const { theme, accent, iconColor, textSize, transparency, panelOpacity, windowEffect } = state.settings;
  share({ theme, accent, iconColor, textSize, transparency, panelOpacity, windowEffect });
  const color = accentColor(accent) ?? "#00b386";
  root.dataset.theme = theme;
  const light = theme === "light" || (theme === "system" && lightQuery.matches);
  const readable = readableAccent(color, light);
  for (const token of ["--title", "--button", "--accent"]) root.style.setProperty(token, readable);
  root.style.setProperty("--on-accent", onColor(readable));
  // Purple is the color the icons were drawn in, so it keeps their original shading.
  setIconColor(iconColor === "purple" ? null : (accentColor(iconColor) ?? null), themeInk(light));
  root.style.zoom = TEXT_ZOOM[textSize];
  // A follower keeps its own fixed tint, so Transparency and the OS effect stay with the main window.
  applyTransparency(root, following ? 0 : transparency, panelOpacity, windowEffect);
}
