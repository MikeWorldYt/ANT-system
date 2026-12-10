// The dictionary editor window: a node's dictionary.md with line numbers, saved as the user types and checked line by line.
import "../../styles/index.css";
import { el } from "../dom";
import { textButton } from "../atoms/button";
import { iconButton } from "../atoms/icon-button";
import { installCommentKeys } from "./dictionary-comments";
import { buildDictionaryAi, cancelDictionaryBuild, checkDictionary, describeError, readDictionary, saveDictionary } from "../../services/ipc/api";
import { inDownloads, type DictionaryIssue } from "../../services/ipc/types";

const SAVE_DELAY = 400;

const clock = (ms: number): string => `${Math.floor(ms / 60000)}:${String(Math.floor(ms / 1000) % 60).padStart(2, "0")}`;

function statusText(issues: DictionaryIssue[]): string {
  const first = issues[0];
  if (!first) return "No problems found.";
  const more = issues.length > 1 ? ` (+${issues.length - 1} more)` : "";
  return `Line ${first.line}: ${first.message}${more}`;
}

export async function mountDictionaryEditor(folder: string[]): Promise<void> {
  const app = document.querySelector<HTMLDivElement>("#app");
  if (!app) throw new Error("Missing #app mount point");
  const gutter = el("div", { class: "dict-gutter", "aria-hidden": "true" });
  const text = el("textarea", { class: "dict-text", spellcheck: "false", "aria-label": inDownloads(folder) ? "Dictionary of Downloads" : `Dictionary of /${folder.join("/")}`, wrap: "off" });
  // A frame drawn behind the text around the entry the caret is in, instead of a frame around the whole editor.
  const block = el("div", { class: "dict-block", "aria-hidden": "true" });
  const status = el("span", { class: "status-text", role: "status", "aria-live": "polite" });
  const list = el("ul", { class: "dict-issues", "aria-label": "Problems" });
  const build = iconButton("Build dictionary with AI", "sparkles", () => void runBuild());
  build.classList.add("dict-build");
  // The AI reports no steps, so the bar is indeterminate and the elapsed time is what shows it still works.
  const elapsed = el("span", { class: "dict-elapsed", role: "timer" }, "0:00");
  const cancel = textButton("Cancel", "dict-cancel");
  const progress = el("div", { class: "dict-progress" }, el("span", { class: "dict-bar", role: "progressbar", "aria-label": "Building the dictionary with AI" }), elapsed, cancel);
  progress.hidden = true;
  const title = el("h1", { class: "dict-title" }, inDownloads(folder) ? "%TEMP%/ANT/automations/downloads/dictionary.md" : `/${folder.join("/")}/.ant/dictionary.md`);
  app.replaceChildren(
    el("main", { class: "dict-editor" }, el("header", { class: "dict-head" }, title, build), progress, el("div", { class: "dict-body" }, gutter, el("div", { class: "dict-pane" }, block, text)), list, el("footer", { class: "status-line" }, status)),
  );

  let issues: DictionaryIssue[] = [];
  const setStatus = (level: "info" | "warning" | "error", message: string): void => {
    status.dataset.level = level;
    status.textContent = message;
    status.title = message;
  };

  // Moves the caret to a line, so a problem in the list is one click from its place.
  const goTo = (line: number): void => {
    const start = text.value.split("\n").slice(0, line - 1).reduce((n, l) => n + l.length + 1, 0);
    text.focus();
    text.setSelectionRange(start, start + (text.value.split("\n")[line - 1]?.length ?? 0));
    const height = parseFloat(getComputedStyle(text).lineHeight) || 18;
    text.scrollTop = Math.max(0, (line - 3) * height);
  };

  const paint = (): void => {
    const count = text.value.split("\n").length;
    const marks = new Map(issues.map((i) => [i.line, i.level]));
    gutter.replaceChildren(...Array.from({ length: count }, (_, k) => el("div", { class: `dict-line ${marks.get(k + 1) ?? ""}` }, String(k + 1))));
    gutter.scrollTop = text.scrollTop;
    list.replaceChildren(
      ...issues.map((i) => {
        const item = el("button", { type: "button", class: `dict-issue ${i.level}` }, `${i.line}: ${i.message}`);
        item.addEventListener("click", () => goTo(i.line));
        return el("li", {}, item);
      }),
    );
    const worst = issues.some((i) => i.level === "error") ? "error" : issues.length > 0 ? "warning" : "info";
    setStatus(worst, statusText(issues));
  };

  let timer: number | undefined;
  let saving = Promise.resolve();
  const save = (): void => {
    const value = text.value;
    saving = saving.then(async () => {
      try {
        issues = await saveDictionary(folder, value);
        if (text.value === value) paint();
      } catch (e) {
        setStatus("error", `Not saved: ${describeError(e)}`);
      }
    });
  };

  text.addEventListener("input", () => {
    paint();
    setStatus("info", "Saving…");
    window.clearTimeout(timer);
    timer = window.setTimeout(save, SAVE_DELAY);
  });
  // An entry runs from its heading to the line before the next one, so the blank lines after it still read as part of it.
  const frame = (): void => {
    const lines = text.value.split("\n");
    const at = text.value.slice(0, text.selectionStart).split("\n").length - 1;
    // `### files` belongs to the entry above it, so it never starts or ends a frame.
    const opens = (line: string | undefined): boolean => !!line?.startsWith("#") && !/^###\s*files\s*$/i.test(line.trim());
    let start = at;
    while (start >= 0 && !opens(lines[start])) start--;
    if (document.activeElement !== text || start < 0) {
      block.hidden = true;
      return;
    }
    let end = start + 1;
    while (end < lines.length && !opens(lines[end])) end++;
    const height = parseFloat(getComputedStyle(text).lineHeight) || 18;
    const pad = parseFloat(getComputedStyle(text).paddingTop) || 0;
    block.hidden = false;
    block.style.top = `${pad + start * height - text.scrollTop}px`;
    block.style.height = `${(end - start) * height}px`;
    // Stops short of the scrollbar, whose width depends on the system.
    block.style.right = `${text.offsetWidth - text.clientWidth + 4}px`;
  };
  for (const name of ["input", "click", "keyup", "select", "focus", "blur"]) text.addEventListener(name, frame);
  installCommentKeys(text);
  text.addEventListener("scroll", () => {
    gutter.scrollTop = text.scrollTop;
    frame();
  });
  // The AI client takes minutes, so the text stays read-only (still selectable) until it answers or is cancelled; the answer goes in as typing does, saved and undone with Ctrl+Z.
  let building = false;
  const runBuild = async (): Promise<void> => {
    if (building) return;
    building = true;
    if (timer !== undefined) {
      window.clearTimeout(timer);
      save();
    }
    await saving;
    text.readOnly = build.disabled = true;
    build.setAttribute("aria-busy", "true");
    const started = Date.now();
    elapsed.textContent = clock(0);
    const ticker = window.setInterval(() => (elapsed.textContent = clock(Date.now() - started)), 1000);
    cancel.disabled = false;
    progress.hidden = false;
    cancel.focus();
    setStatus("info", "Building the dictionary with AI, this can take a few minutes. You can cancel at any time.");
    try {
      const built = await buildDictionaryAi(folder, text.value);
      text.readOnly = false;
      if (built === null) {
        setStatus("info", "Build cancelled, the dictionary was left as it was.");
      } else {
        text.focus();
        text.select();
        if (!document.execCommand("insertText", false, built)) {
          text.value = built;
          text.dispatchEvent(new Event("input"));
        }
        text.setSelectionRange(0, 0);
        text.scrollTop = 0;
      }
    } catch (e) {
      setStatus("error", `Not built: ${describeError(e)}`);
    } finally {
      window.clearInterval(ticker);
      progress.hidden = true;
      text.readOnly = build.disabled = false;
      build.removeAttribute("aria-busy");
      building = false;
      if (progress.contains(document.activeElement) || document.activeElement === document.body) build.focus();
    }
  };
  cancel.addEventListener("click", () => {
    cancel.disabled = true;
    setStatus("info", "Cancelling the build…");
    cancelDictionaryBuild(folder).catch((e: unknown) => setStatus("error", `Could not cancel: ${describeError(e)}`));
  });

  // A save still waiting when the window closes runs at once, so the last keystrokes reach the file.
  window.addEventListener("beforeunload", () => { if (timer !== undefined) save(); });

  try {
    text.value = await readDictionary(folder);
    // Opening only checks; the file is written once the user types, so an untouched folder gets no dictionary.
    issues = await checkDictionary(text.value);
    paint();
  } catch (e) {
    text.disabled = build.disabled = true;
    setStatus("error", `Could not read the dictionary: ${describeError(e)}`);
  }
}
