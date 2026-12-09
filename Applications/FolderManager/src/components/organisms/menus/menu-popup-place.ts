// Where the popup's menu and flyout go on the monitor, in on-screen CSS pixels from the work area's corner, by the same rules as the in-window menu.
import { EDGE } from "../../molecules/menu";
import type { MenuScreen } from "../../../services/ipc/types";

export interface Box {
  left: number;
  top: number;
  width: number;
  height: number;
}

export const areaOf = (s: MenuScreen) => ({ width: s.area.width / s.scale, height: s.area.height / s.scale });

export const anchorOf = (s: MenuScreen) => ({ x: (s.x - s.area.x) / s.scale, y: (s.y - s.area.y) / s.scale });

// Past an edge it opens from its other corner, as native menus do, then stays inside the work area.
export function placeAt(size: { width: number; height: number }, x: number, y: number, s: MenuScreen): Box {
  const area = areaOf(s);
  const { width, height } = size;
  const left = x + width > area.width - EDGE && x - width >= EDGE ? x - width : x;
  const top = y + height > area.height - EDGE && y - height >= EDGE ? y - height : y;
  return {
    left: Math.max(EDGE, Math.min(left, area.width - width - EDGE)),
    top: Math.max(EDGE, Math.min(top, area.height - height - EDGE)),
    width,
    height,
  };
}

export function beside(trigger: Box, size: { width: number; height: number }, s: MenuScreen): Box {
  const right = trigger.left + trigger.width;
  const x = right + size.width + EDGE <= areaOf(s).width ? right : trigger.left - size.width;
  return placeAt(size, x, trigger.top - 4, s);
}

export function around(boxes: Box[], pad: number): Box {
  const left = Math.min(...boxes.map((b) => b.left)) - pad;
  const top = Math.min(...boxes.map((b) => b.top)) - pad;
  const right = Math.max(...boxes.map((b) => b.left + b.width)) + pad;
  const bottom = Math.max(...boxes.map((b) => b.top + b.height)) + pad;
  return { left, top, width: right - left, height: bottom - top };
}

export function physical(b: Box, s: MenuScreen): { x: number; y: number; width: number; height: number } {
  const x = Math.round(s.area.x + b.left * s.scale);
  const y = Math.round(s.area.y + b.top * s.scale);
  return { x, y, width: Math.ceil(b.width * s.scale) + 1, height: Math.ceil(b.height * s.scale) + 1 };
}
