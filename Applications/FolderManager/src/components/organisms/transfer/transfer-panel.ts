// The transfer window's panel: the running copy, move or deletion, compact by default, with its graph and stats for big jobs or on demand.
import { getCurrentWindow } from "@tauri-apps/api/window";
import { emit } from "@tauri-apps/api/event";
import { cancelTransfer, dismissTransferWindow, fitTransferWindow, pauseTransfer } from "../../../services/ipc/api";
import { onTransfer } from "../../../services/ipc/events";
import { reducedMotion } from "../../../services/motion";
import { textZoom } from "../../../hooks/appearance";
import { reportError } from "../bars/status-line";
import { SAMPLES, type Sample } from "./transfer-chart";
import { bytesText, routeText, shareOf, timeText, titleText } from "./transfer-format";
import { transferView } from "./transfer-view";
import type { TransferProgress } from "../../../services/ipc/types";

const SAMPLE_MS = 1000;
const ETA_SAMPLES = 5;
const BIG_BYTES = 256 * 1024 * 1024;
const BIG_FILES = 20;
const LONG_MS = 10_000;
const DISMISS_SECONDS = 3;
const ARIA_MS = 1000;
const MILESTONE = 25;

const warn = (label: string) => (e: unknown) => reportError("warning", e, label);

export interface TransferPanel {
  refit: () => void;
}

export function installTransferPanel(host: HTMLElement): TransferPanel {
  const v = transferView();
  host.replaceChildren(v.panel);

  let job = -1;
  let last: TransferProgress | null = null;
  let seenAt = 0;
  let mark = { at: 0, bytes: 0, files: 0 };
  let samples: Sample[] = [];
  let top = 0;
  let expanded = false;
  let chosen = false;
  let ariaAt = 0;
  let milestone = 0;
  let countdown = 0;
  let timer = 0;
  // One fit at a time, so a growth never races the next one.
  let fitting: Promise<void> = Promise.resolve();

  function fit(animate: boolean): void {
    fitting = fitting
      .then(() => fitTransferWindow(expanded, animate && !reducedMotion(), textZoom()))
      .then((narrow) => void v.panel.classList.toggle("narrow", narrow), warn("Window size"));
  }

  function showDetails(on: boolean): void {
    expanded = on;
    v.details.hidden = !on;
    v.toggle.setAttribute("aria-expanded", String(on));
  }

  const big = (p: TransferProgress, now: number): boolean => p.bytesTotal >= BIG_BYTES || p.filesTotal >= BIG_FILES || (!p.finished && now - seenAt > LONG_MS);
  const announce = (text: string): void => void (v.live.textContent = text);

  function stopCountdown(): void {
    window.clearInterval(timer);
    timer = 0;
  }

  function dismiss(): void {
    stopCountdown();
    dismissTransferWindow().catch(warn("Close"));
  }

  // Pointing at or working in the window holds the countdown.
  const held = (): boolean => v.panel.matches(":hover") || (document.hasFocus() && v.panel.matches(":focus-within"));

  function startCountdown(): void {
    countdown = DISMISS_SECONDS;
    v.eta.textContent = `Closes in ${countdown} s`;
    timer = window.setInterval(() => {
      if (held()) return;
      countdown -= 1;
      if (countdown <= 0) dismiss();
      else v.eta.textContent = `Closes in ${countdown} s`;
    }, 1000);
  }

  // The window may first see a job already under way, so speeds count from what it had done by then.
  function reset(p: TransferProgress, now: number): void {
    job = p.id;
    last = null;
    seenAt = now;
    mark = { at: now, bytes: p.bytesDone, files: p.filesDone };
    samples = [];
    top = 0;
    ariaAt = 0;
    milestone = 0;
    chosen = false;
    stopCountdown();
    v.chart.draw(samples);
    showDetails(big(p, now));
    fit(false);
    if (!p.finished) announce(`${p.action} ${routeText(p)}`);
  }

  function sample(p: TransferProgress, now: number): void {
    if (now - mark.at < SAMPLE_MS) return;
    const secs = (now - mark.at) / 1000;
    samples = [...samples, { bytes: (p.bytesDone - mark.bytes) / secs, files: (p.filesDone - mark.files) / secs }].slice(-SAMPLES);
    mark = { at: now, bytes: p.bytesDone, files: p.filesDone };
    top = Math.max(top, samples.at(-1)?.bytes ?? 0);
    v.chart.draw(samples);
  }

  function setCorner(closing: boolean): void {
    const label = closing ? "Close" : "Minimize";
    if (v.corner.title === label) return;
    v.corner.className = `transfer-icon-btn ${closing ? "close" : "minimize"}`;
    v.corner.setAttribute("aria-label", label);
    v.corner.title = label;
  }

  function etaText(p: TransferProgress): string {
    if (p.paused) return `${bytesText(p.bytesDone)} of ${bytesText(p.bytesTotal)}`;
    const recent = samples.slice(-ETA_SAMPLES);
    const speed = recent.reduce((a, s) => a + s.bytes, 0) / Math.max(1, recent.length);
    return speed > 0 ? `${bytesText(speed)}/s · ${timeText((p.bytesTotal - p.bytesDone) / speed)} remaining` : "Estimating...";
  }

  function render(p: TransferProgress, now: number): void {
    const share = shareOf(p);
    const route = routeText(p);
    v.title.textContent = titleText(p);
    v.panel.classList.toggle("finished", p.finished && p.failed === 0);
    v.pause.hidden = v.cancel.hidden = p.finished;
    v.pause.textContent = p.paused ? "Resume" : "Pause";
    setCorner(p.finished);
    v.route.textContent = route;
    v.route.title = route;
    v.percent.textContent = `${Math.floor(share)}%`;
    v.bar.value = share;
    v.filesLabel.textContent = p.action === "Deleting" ? "Items" : "Files";
    v.currentValue.textContent = `${bytesText(samples.at(-1)?.bytes ?? 0)}/s`;
    v.peakValue.textContent = `${bytesText(top)}/s`;
    v.totalValue.textContent = `${bytesText(p.bytesDone)} / ${bytesText(p.bytesTotal)}`;
    v.filesValue.textContent = `${p.filesDone} / ${p.filesTotal}`;
    v.name.textContent = p.current;
    v.name.title = p.current;
    if (!p.finished) v.eta.textContent = etaText(p);
    else if (p.failed > 0) v.eta.textContent = "Incomplete";
    if (p.finished || now - ariaAt >= ARIA_MS) {
      ariaAt = now;
      v.bar.setAttribute("aria-valuetext", `${Math.floor(share)}%, ${bytesText(p.bytesDone)} of ${bytesText(p.bytesTotal)}`);
    }
  }

  function milestones(p: TransferProgress, prev: TransferProgress | null): void {
    if (p.finished) return announce(titleText(p));
    if (prev && prev.paused !== p.paused) return announce(p.paused ? "Paused" : "Resumed");
    const reached = Math.floor(shareOf(p) / MILESTONE) * MILESTONE;
    if (reached > milestone && reached < 100) {
      milestone = reached;
      announce(`${reached}% done`);
    }
  }

  v.toggle.addEventListener("click", () => {
    chosen = true;
    showDetails(!expanded);
    fit(true);
  });
  v.pause.addEventListener("click", () => { if (last) pauseTransfer(!last.paused).catch(warn("Pause")); });
  v.cancel.addEventListener("click", () => void cancelTransfer().catch(warn("Cancel")));
  v.corner.addEventListener("click", () => {
    if (last?.finished) dismiss();
    else getCurrentWindow().minimize().catch(warn("Minimize"));
  });
  document.addEventListener("keydown", (e) => { if (e.key === "Escape" && last?.finished) dismiss(); });

  const listening = onTransfer((p) => {
    const now = performance.now();
    if (p.id !== job) reset(p, now);
    // A tick sent just before the end must not undo the finished state.
    else if (last?.finished) return;
    const prev = last;
    last = p;
    sample(p, now);
    if (!chosen && !expanded && big(p, now)) {
      showDetails(true);
      fit(true);
    }
    render(p, now);
    milestones(p, prev);
    if (p.finished && p.failed === 0) startCountdown();
  });
  // The backend waits for this before it sends frames, so the window misses none.
  listening.then(() => emit("fm://transfer-ready")).catch(warn("Transfer progress unavailable"));
  return { refit: () => fit(false) };
}
