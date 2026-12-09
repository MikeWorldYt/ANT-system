// Fixed choices for the filters the database knows nothing about, and the date picker that fills `modified:` and `created:`.
import type { Suggestion } from "../../services/ipc/api";
import { el } from "../dom";

const EXTS = ["jpg", "jpeg", "png", "gif", "webp", "svg", "psd", "ai", "mp4", "mov", "mkv", "avi", "mp3", "wav", "pdf", "docx", "xlsx", "pptx", "txt", "md", "zip", "rar", "lnk", "exe"];
export const KINDS: [string, string][] = [["image", "jpg, png, psd…"], ["video", "mp4, mov, mkv…"], ["audio", "mp3, wav…"], ["doc", "pdf, docx, txt…"], ["sheet", "xlsx, csv…"], ["slides", "pptx…"], ["archive", "zip, rar…"], ["code", "ts, rs, py…"]];
export const TYPES: [string, string][] = [["file", "Files only"], ["folder", "Any folder"], ["node", "Nodes only"], ["worknode", "Worknodes only"]];
export const SIZES: [string, string][] = [[">1mb", "Over 1 MB"], [">10mb", "Over 10 MB"], [">100mb", "Over 100 MB"], [">1gb", "Over 1 GB"], ["<100kb", "Under 100 KB"]];
export const DEPTHS: [string, string][] = [["1", "Only the folder itself"], ["2", "Two levels down"], ["3", "Three levels down"]];

export const DATE_KEYS = ["modified", "created"];

// Other names for one filter; a picked value is shown under the main name.
export const ALIASES: Record<string, string> = { from: "in", client: "owner", holder: "owner" };
export const mainKey = (key: string): string => (Object.hasOwn(ALIASES, key) ? ALIASES[key] : undefined) ?? key;

export const FILTERS: [string, string][] = [
  ["in", "Search inside a folder"],
  ["from", "Same as in:"],
  ["exclude", "Leave out folders or words"],
  ["ext", "File extension"],
  ["kind", "Image, video, doc…"],
  ["type", "File, folder, node or worknode"],
  ["size", "File size"],
  ["modified", "Date modified"],
  ["created", "Date created"],
  ["name", "Exact name"],
  ["depth", "Levels below the folder"],
  ["status", "Worknode status"],
  ["owner", "Project owner"],
  ["client", "Same as owner:"],
  ["holder", "Same as owner:"],
  ["tag", "Worknode tag"],
];

const pick = <T>(items: readonly T[]): T | undefined => items[Math.floor(Math.random() * items.length)];

// Sample values the help panel offers per filter; the fixed choices rotate, the rest are placeholders until the storage supplies real ones.
export const filterExamples = (): Record<string, string[]> => {
  const year = new Date().getFullYear();
  return {
    in: ["400. WORK"],
    exclude: ["archive"],
    ext: [pick(EXTS) ?? "jpg"],
    kind: [pick(KINDS)?.[0] ?? "image"],
    type: [pick(TYPES)?.[0] ?? "worknode"],
    size: [pick(SIZES)?.[0] ?? ">10mb"],
    modified: [pick(DATE_PRESETS())?.[0] ?? ">=2026-01-01"],
    created: [`${year - 1}-01-01..${year}-01-01`],
    name: ["exact"],
    depth: [pick(DEPTHS)?.[0] ?? "2"],
    status: ["in-progress"],
    owner: ["Acme"],
    tag: ["plans"],
  };
};

// Keys whose examples can come from the storage's own values.
export const SAMPLED_KEYS = ["in", "name", "status", "owner", "tag"];

// Filter names a word being typed may start, a whole name included so its colon can still be offered.
export function filterNames(word: string): Suggestion[] {
  const w = word.toLowerCase();
  return FILTERS.filter(([key]) => key.startsWith(w)).map(([key, hint]) => ({ value: key, label: `${key}:`, hint }));
}

const iso = (d: Date) => `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;

function daysAgo(n: number): string {
  const d = new Date();
  d.setDate(d.getDate() - n);
  return iso(d);
}

export const DATE_PRESETS = (): [string, string][] => [
  [`=${iso(new Date())}`, "Today"],
  [`>=${daysAgo(7)}`, "Last 7 days"],
  [`>=${daysAgo(30)}`, "Last 30 days"],
  [`=${new Date().getFullYear()}`, "This year"],
];

const FIXED = new Map<string, [string, string][]>([["kind", KINDS], ["type", TYPES], ["size", SIZES], ["depth", DEPTHS]]);
const withoutComparison = (value: string) => value.replace(/^[<>=]+/, "");

const choices = (pairs: [string, string][], prefix: string): Suggestion[] =>
  pairs.filter(([value, hint]) => [value, hint].some((v) => v.toLowerCase().includes(prefix.toLowerCase()))).map(([value, hint]) => ({ value, label: value, hint }));

// Null for keys whose values come from the database.
export function fixedChoices(key: string, prefix: string): Suggestion[] | null {
  if (key === "ext") return choices(EXTS.map((e) => [e, ""]), prefix.replace(/^\./, ""));
  const fixed = FIXED.get(key);
  if (fixed) return choices(fixed, prefix);
  if (DATE_KEYS.includes(key)) return DATE_PRESETS().map(([value, label]) => ({ value, label, hint: withoutComparison(value) }));
  return null;
}

// Readable chip text for a date value such as ">=2025-01-10".
export function dateLabel(value: string): string {
  const [from, to] = value.split("..");
  if (to !== undefined) return `${from} → ${to}`;
  const date = withoutComparison(value);
  if (value.startsWith(">")) return `since ${date}`;
  if (value.startsWith("<")) return `before ${date}`;
  return date;
}

// A row under the suggestions: after, on or before a day picked in the calendar, or between two days.
export function datePicker(onPick: (value: string) => void): HTMLLIElement {
  const mode = el(
    "select",
    { class: "adv-date-mode", "aria-label": "Compare" },
    el("option", { value: ">=" }, "Since"),
    el("option", { value: "=" }, "On"),
    el("option", { value: "<" }, "Before"),
    el("option", { value: ".." }, "Between"),
  );
  const day = el("input", { type: "date", class: "adv-date", "aria-label": "Date" });
  const to = el("input", { type: "date", class: "adv-date", "aria-label": "Until date", hidden: "" });
  const range = () => mode.value === "..";
  const send = () => {
    if (!day.value) return;
    if (!range()) return onPick(`${mode.value}${day.value}`);
    if (!to.value) return;
    // Days picked in either order still make a forward range.
    const [a, b] = [day.value, to.value].sort();
    onPick(`${a}..${b}`);
  };
  mode.addEventListener("change", () => {
    to.hidden = !range();
    day.setAttribute("aria-label", range() ? "From date" : "Date");
    send();
  });
  day.addEventListener("change", send);
  to.addEventListener("change", send);
  return el("li", { class: "adv-date-row", role: "presentation" }, mode, day, to);
}
