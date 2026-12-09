// The words and numbers the transfer window shows, kept apart from its layout and its timing.
import { plural } from "../../../services/plural";
import type { TransferProgress } from "../../../services/ipc/types";

// Said once the job ends, so it reads as finished rather than stuck at 100%.
const DONE: Record<string, string> = { Copying: "Copied successfully", Moving: "Moved successfully", Deleting: "Sent to the Recycle Bin" };
const FAILED: Record<string, string> = { Copying: "not copied", Moving: "not moved" };
const UNITS = ["B", "KB", "MB", "GB", "TB"];

export function bytesText(n: number): string {
  let i = 0;
  while (n >= 1024 && i < UNITS.length - 1) {
    n /= 1024;
    i++;
  }
  return `${n.toFixed(i === 0 ? 0 : 1)} ${UNITS[i]}`;
}

export function timeText(seconds: number): string {
  const s = Math.max(0, Math.round(seconds));
  const pad = (v: number) => String(v).padStart(2, "0");
  return `${pad(Math.floor(s / 3600))}:${pad(Math.floor((s % 3600) / 60))}:${pad(s % 60)}`;
}

export function titleText(p: TransferProgress): string {
  if (p.finished) return p.failed > 0 ? `${plural(p.failed, "item")} ${FAILED[p.action] ?? "not done"}` : (DONE[p.action] ?? "Done");
  return p.paused ? "Paused" : p.action;
}

export const routeText = (p: TransferProgress): string => `${plural(p.filesTotal, p.action === "Deleting" ? "item" : "file")} · ${p.from || "outside"} → ${p.to}`;

export const shareOf = (p: TransferProgress): number => (p.finished && p.failed === 0 ? 100 : p.bytesTotal > 0 ? (p.bytesDone / p.bytesTotal) * 100 : 0);
