// The transfer window's stack of cards: one per job, newest at the bottom, with the window sized to how many there are.
import { emit } from "@tauri-apps/api/event";
import { dismissTransferWindow, fitTransferWindow } from "../../../services/ipc/api";
import { onTransfer } from "../../../services/ipc/events";
import { reducedMotion } from "../../../services/motion";
import { textZoom } from "../../../hooks/appearance";
import { el } from "../../dom";
import { reportError } from "../bars/status-line";
import { createTransferPanel, type TransferPanel } from "./transfer-panel";
import type { TransferProgress } from "../../../services/ipc/types";

const warn = (label: string) => (e: unknown) => reportError("warning", e, label);

export interface TransferList {
  refit: () => void;
}

export function installTransferList(host: HTMLElement): TransferList {
  const list = el("div", { class: "transfer-list" });
  host.replaceChildren(list);

  const panels = new Map<number, TransferPanel>();
  // The last numbers of a job are sent twice, so a closed card must not come back with the repeat.
  const closed = new Set<number>();
  // One fit at a time, so a growth never races the next one.
  let fitting: Promise<void> = Promise.resolve();

  function fit(animate: boolean): void {
    fitting = fitting
      .then(() => {
        if (panels.size === 0) return undefined;
        const tall = [...panels.values()].filter((p) => p.expanded()).length;
        return fitTransferWindow(panels.size - tall, tall, animate && !reducedMotion(), textZoom());
      })
      .then((narrow) => void (narrow !== undefined && list.classList.toggle("narrow", narrow)), warn("Window size"));
  }

  function close(id: number): void {
    const panel = panels.get(id);
    if (!panel) return;
    panel.element.remove();
    panels.delete(id);
    closed.add(id);
    if (panels.size === 0) dismissTransferWindow().catch(warn("Close"));
    else fit(true);
  }

  function open(first: TransferProgress): TransferPanel {
    const panel = createTransferPanel(first, { fit, close });
    panels.set(first.id, panel);
    list.append(panel.element);
    list.scrollTop = list.scrollHeight;
    fit(true);
    return panel;
  }

  document.addEventListener("keydown", (e) => {
    if (e.key !== "Escape") return;
    const done = [...panels.values()].filter((p) => p.finished());
    (done.find((p) => p.element.contains(document.activeElement)) ?? done[0])?.dismiss();
  });

  const listening = onTransfer((p) => {
    if (!closed.has(p.id)) (panels.get(p.id) ?? open(p)).update(p);
  });
  // The backend waits for this before it sends frames, so the window misses none.
  listening.then(() => emit("fm://transfer-ready")).catch(warn("Transfer progress unavailable"));
  return { refit: () => fit(false) };
}
