// Renames several batch tiles in place at once, like a multi-cursor editor: one hidden field takes the keys and every name shows the result.
import { el, keepClicks } from "../../dom";
import { setStatus } from "../../organisms/bars/status-line";
import { plural } from "../../../services/plural";
import { keyOf, notify, state } from "../../../services/store/state";
import { batch } from "../../../hooks/automations/batch";
import { listed, renameProblem } from "../../../hooks/automations/batch-rename-disk";
import { quickRename } from "../../../hooks/automations/batch-undo";
import { currentSplit, paneOn } from "../../../hooks/split";
import { arrow, erase, finalName, lineHistory, moveTo, rangeOf, tailOf, withText, type Line, type Side } from "./batch-multi-text";

interface Edit {
  scope: HTMLElement;
  follow(view: string | null): void;
  close(): void;
}

let edit: Edit | null = null;

// Called after each draw of a batch pane; null when the pane no longer shows the batch.
export function followMultiRename(scope: HTMLElement, view: string | null): void {
  if (edit?.scope === scope) edit.follow(view);
}

const inName = (t: EventTarget | null): boolean => t instanceof Element && t.closest(".batch-multi-box, .status-line") !== null;

// The scrollbar belongs to the scroller itself; using it only looks for a name.
function onScrollbar(ev: PointerEvent, scope: HTMLElement): boolean {
  const r = scope.getBoundingClientRect();
  return ev.target === scope && (ev.clientX >= r.left + scope.clientLeft + scope.clientWidth || ev.clientY >= r.top + scope.clientTop + scope.clientHeight);
}

export function startMultiRename(scope: HTMLElement, side: Side, start: Line[]): void {
  edit?.close();
  const owner = batch;
  const view = paneOn(currentSplit()?.right ?? false)?.views.current().id;
  if (!owner || start.length === 0) return;
  let lines = start;
  let applying = false;
  let composing = "";
  const boxes = new Map(lines.map((l) => [l, el("div", { class: "name-input batch-multi-box" })]));
  const planned = new Map<HTMLElement, Node[]>();
  const history = lineHistory(() => lines);
  const sink = el("textarea", { class: "batch-multi-sink", "aria-label": `Rename ${plural(lines.length, "file")} at once. Enter renames, Escape cancels.`, spellcheck: "false", autocomplete: "off", rows: "1" });
  const focus = (): void => sink.focus({ preventScroll: true });

  const paint = (): void => {
    for (const [line, box] of boxes) paintLine(box, composing ? withText(line, composing) : line, line.ext);
    // The IME opens its candidates beside the field, so it waits by the first name on screen.
    const at = [...boxes.values()].find((b) => b.offsetParent)?.querySelector(".batch-caret")?.getBoundingClientRect();
    if (at) Object.assign(sink.style, { left: `${at.left}px`, top: `${at.top}px` });
  };
  const each = (kind: string | null, run: (line: Line) => void): void => {
    if (applying) return;
    lines.forEach(run);
    if (kind === null) history.rest();
    else history.note(kind);
    paint();
  };
  const type = (kind: string, textOf: (line: Line) => string): void => each(kind, (l) => void (textOf(l) && Object.assign(l, withText(l, textOf(l)))));

  const unmount = (box: HTMLElement): void => {
    const label = box.parentElement;
    label?.classList.remove("renaming");
    label?.replaceChildren(...(planned.get(box) ?? []));
  };
  const drop = (gone: Line[]): void => {
    if (gone.length === 0) return;
    for (const line of gone) {
      const box = boxes.get(line);
      if (box) unmount(box);
      boxes.delete(line);
    }
    lines = lines.filter((l) => !gone.includes(l));
    setStatus("warning", `${gone.length === 1 ? `"${gone[0]?.name ?? ""}" left` : `${gone.length} files left`} the rename: no longer in the folder.`);
    if (lines.length === 0) close();
  };
  // A redraw makes new tiles; each name goes back to the tile of its own file, never by position.
  const mount = (): void => {
    const tiles = new Map([...scope.querySelectorAll<HTMLElement>(".batch-tile")].map((t) => [t.dataset.key, t]));
    for (const [line, box] of boxes) {
      const label = tiles.get(keyOf([...owner.folder, line.name]))?.querySelector<HTMLElement>(".batch-tile-name");
      if (!label || label === box.parentElement) continue;
      planned.set(box, [...label.childNodes]);
      label.classList.add("renaming");
      label.replaceChildren(box);
    }
    paint();
  };

  async function apply(): Promise<void> {
    if (applying || !owner) return;
    if (state.busy) return setStatus("warning", "Another operation is running. Press Enter again when it ends.");
    applying = true;
    try {
      const nodes = await listed(owner.folder);
      if (edit !== mine) return;
      drop(lines.filter((l) => !nodes.get(l.name)?.file));
      const pairs = lines.map((l) => ({ from: l.name, to: finalName(l) })).filter((p) => p.from !== p.to);
      const problem = renameProblem(pairs, nodes);
      if (problem) return setStatus("warning", problem);
      if (edit !== mine) return;
      if (pairs.length > 0) {
        notify();
        const end = await quickRename(owner, pairs);
        if (end === "undone") return;
        // After a stuck rename a name may belong to another file, so the edit cannot go on.
        if (end === "done") setStatus("info", `Renamed ${plural(pairs.length, "file")}. Ctrl+Z takes it back.`);
      }
      close();
    } catch (e) {
      setStatus("error", "The folder could not be read, so no file was renamed.", String(e));
    } finally {
      applying = false;
    }
  }

  const copy = (): void => {
    for (const l of lines) l.clip = l.stem.slice(...rangeOf(l));
    const text = lines.map((l) => l.clip).join("\n");
    if (text.trim()) navigator.clipboard.writeText(text).catch((e: unknown) => setStatus("warning", "The text could not be copied.", String(e)));
  };
  const cut = (): void => {
    copy();
    each("cut", (l) => l.anchor !== l.head && erase(l, 1, false));
  };

  function onKey(ev: KeyboardEvent): void {
    ev.stopPropagation();
    // Keys of an IME or a dead key are its own until the character arrives.
    if (ev.isComposing || ev.keyCode === 229) return;
    // AltGr reads as Ctrl+Alt and types characters such as @.
    const mod = (ev.ctrlKey || ev.metaKey) && !ev.altKey;
    const key = mod ? ev.key.toLowerCase() : ev.key;
    const shift = ev.shiftKey;
    const moves: Record<string, (l: Line) => void> = {
      ArrowLeft: (l) => arrow(l, -1, mod, shift),
      ArrowRight: (l) => arrow(l, 1, mod, shift),
      Home: (l) => moveTo(l, 0, shift),
      End: (l) => moveTo(l, l.stem.length, shift),
    };
    const move = moves[{ ArrowUp: "Home", ArrowDown: "End" }[ev.key] ?? ev.key];
    if (ev.key === "Escape") {
      if (!applying) close();
    } else if (ev.key === "Enter") void apply();
    else if (move) each(null, move);
    else if (ev.key === "Delete" && shift) cut();
    else if (ev.key === "Backspace" || ev.key === "Delete") each("erase", (l) => erase(l, ev.key === "Delete" ? 1 : -1, mod));
    else if (mod && key === "a") each(null, (l) => Object.assign(l, { anchor: 0, head: l.stem.length }));
    else if (mod && (key === "z" || key === "y")) {
      if (!applying) history.go(key === "y" || shift ? 1 : -1);
      paint();
    } else if (mod && key === "c") copy();
    else if (mod && key === "x") cut();
    // The rest types into the field; paste needs its default, and no other shortcut or browser key may act from here.
    else if (ev.altKey || ((!mod || key === "v" || ev.key === "Control" || ev.key === "Meta") && !/^(Tab|F\d|F1[01])$/.test(ev.key))) return;
    ev.preventDefault();
  }

  const clean = (text: string): string => text.replace(/[\r\n]+$/, "").replace(/\s*[\r\n]+\s*/g, " ").replace(/\p{Cc}/gu, "");
  const flush = (): void => {
    const text = clean(sink.value);
    sink.value = "";
    composing = "";
    if (text) type("type", () => text);
    else paint();
  };
  sink.addEventListener("keydown", onKey);
  sink.addEventListener("input", (ev) => {
    if (!(ev instanceof InputEvent && ev.isComposing)) flush();
  });
  sink.addEventListener("compositionupdate", (ev) => {
    composing = ev.data;
    paint();
  });
  sink.addEventListener("compositionend", flush);
  sink.addEventListener("paste", (ev) => {
    ev.preventDefault();
    const text = (ev.clipboardData?.getData("text/plain") ?? "").replace(/\r\n/g, "\n");
    // What was copied here goes back name by name.
    const own = text.trim() !== "" && text === lines.map((l) => l.clip).join("\n");
    type("paste", (l) => (own ? l.clip : clean(text)));
    history.rest();
  });
  sink.addEventListener("contextmenu", (ev) => ev.preventDefault());
  // Another window or a dialog may hold the keyboard for a while; anything else gives it back, as only a press outside ends the edit.
  sink.addEventListener("blur", () => setTimeout(() => edit === mine && document.hasFocus() && !document.querySelector("dialog[open]") && focus()));

  for (const [line, box] of boxes) {
    keepClicks(box);
    box.addEventListener("contextmenu", (ev) => {
      ev.preventDefault();
      ev.stopPropagation();
    });
    box.addEventListener("mousedown", (ev) => {
      // Without its default the press neither takes the focus nor starts a page selection.
      ev.preventDefault();
      focus();
      if (ev.button !== 0 || composing) return;
      // The same distance from the start in every name, or from where a suffix goes, so the carets stay aligned.
      const base = (l: Line): number => (side === "prefix" ? 0 : tailOf(l.stem));
      const by = offsetAt(box, ev.clientX, ev.clientY, line.stem.length) - base(line);
      each(null, (l) => moveTo(l, base(l) + by, ev.shiftKey));
    });
  }
  const outside = (ev: PointerEvent): void => {
    if (!applying && !inName(ev.target) && !onScrollbar(ev, scope)) close();
  };
  document.addEventListener("pointerdown", outside, true);
  window.addEventListener("focus", focus);

  function close(): void {
    if (edit !== mine) return;
    edit = null;
    document.removeEventListener("pointerdown", outside, true);
    window.removeEventListener("focus", focus);
    for (const box of boxes.values()) unmount(box);
    sink.remove();
  }

  const mine: Edit = {
    scope,
    close,
    follow(now) {
      if (batch !== owner || now !== view) return close();
      // While the files are being renamed their tiles come and go by themselves.
      const names = new Set(owner.rows.map((r) => r.file));
      if (!applying) drop(lines.filter((l) => !names.has(l.name)));
      if (edit === mine) mount();
    },
  };
  edit = mine;
  document.body.append(sink);
  mount();
  focus();
}

// Draws one name with its own caret and selection, as the browser only paints those in the focused field.
const part = (text: string, at: number, cls = ""): HTMLElement => el("span", { class: cls, "data-at": String(at) }, text);

function paintLine(box: HTMLElement, line: { stem: string; anchor: number; head: number }, ext: string): void {
  const { stem, anchor, head } = line;
  const [a, b] = rangeOf(line);
  const caret = el("span", { class: "batch-caret", "aria-hidden": "true" });
  const picked = a === b ? [] : [part(stem.slice(a, b), a, "batch-multi-picked")];
  box.replaceChildren(part(stem.slice(0, a), 0), ...(head < anchor ? [caret, ...picked] : [...picked, caret]), part(stem.slice(b), b), part(ext, stem.length, "batch-multi-ext"));
}

// A press beside the text counts as its end.
function offsetAt(box: HTMLElement, x: number, y: number, end: number): number {
  const hit = document.caretRangeFromPoint(x, y);
  const at = hit?.startContainer.parentElement?.dataset.at;
  return hit && at !== undefined && hit.startContainer instanceof Text && box.contains(hit.startContainer) ? Math.min(Number(at) + hit.startOffset, end) : end;
}
