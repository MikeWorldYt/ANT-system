// Folder icon per node: link, locked, worknode and git variants, and a barred folder for nodes that do not take files.
import folderSvg from "../../assets/icons/folder.svg?raw";
import folderNoFlagSvg from "../../assets/icons/folder-noflag.svg?raw";
import folderOpenSvg from "../../assets/icons/folder-open.svg?raw";
import folderOpenNoFlagSvg from "../../assets/icons/folder-open-noflag.svg?raw";
import folderLnkSvg from "../../assets/icons/folder-lnk.svg?raw";
import folderLockedSvg from "../../assets/icons/folder-locked.svg?raw";
import folderRevSvg from "../../assets/icons/folder-rev.svg?raw";
import folderResSvg from "../../assets/icons/folder-res.svg?raw";
import folderRecSvg from "../../assets/icons/folder-rec.svg?raw";
import folderSsSvg from "../../assets/icons/folder-ss.svg?raw";
import folderTplSvg from "../../assets/icons/folder-tpl.svg?raw";
import folderCfgSvg from "../../assets/icons/folder-cfg.svg?raw";
import folderWkbSvg from "../../assets/icons/folder-wkb.svg?raw";
import folderWkbGitSvg from "../../assets/icons/folder-wkb-git.svg?raw";
import gitSvg from "../../assets/icons/git.svg?raw";
import recordingsSvg from "../../assets/gui/recordings.svg?raw";
import screenshotsSvg from "../../assets/gui/screenshots.svg?raw";
import templatesSvg from "../../assets/gui/templates.svg?raw";
import fileUrl from "../../assets/icons/file.svg?url";
import { el } from "../dom";
import { imagePending, nativeImage, watchImage } from "../../services/file-images";
import { isWorknode } from "../../services/store/node-info";
import { inSystem, type TreeNode } from "../../services/ipc/types";

// The colors the SVGs were drawn with; the link arrow's blues are not in this list, so they stay.
const DRAWN_BASE = /#7e54d1/gi;
const DRAWN_SHADE = /#7d3de2/gi;

const toUrl = (svg: string) => `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;

const shade = (hex: string) => {
  const n = parseInt(hex.slice(1), 16);
  const dark = (c: number) => Math.round(c * 0.78).toString(16).padStart(2, "0");
  return `#${dark(n >> 16)}${dark((n >> 8) & 255)}${dark(n & 255)}`;
};

const DEFAULT_TINT = "#7e54d1";

const LOCKED_LABEL = "System folder";

const SVGS = { folder: folderSvg, noflag: folderNoFlagSvg, open: folderOpenSvg, openNoflag: folderOpenNoFlagSvg, lnk: folderLnkSvg, locked: folderLockedSvg, REV: folderRevSvg, RES: folderResSvg, REC: folderRecSvg, SS: folderSsSvg, TPL: folderTplSvg, CFG: folderCfgSvg, wkb: folderWkbSvg, wkbGit: folderWkbGitSvg, git: gitSvg };
type Kind = keyof typeof SVGS;

const urls = new Map<string, string>();
let painted: string | null | undefined;
let ink = "#ffffff";

const paint = (svg: string, base: string | null) => (base ? svg.replace(DRAWN_BASE, base).replace(DRAWN_SHADE, shade(base)) : svg);

// Support folders take a darker tone so they read as a darker sibling, not a greyed one.
const SUPPORT = new Set<Kind>(["REV", "RES", "REC", "SS", "TPL"]);
// Support folders take the colour of the normal icon's footer band: the base under a 50% #3f51b5 overlay.
const supportOf = (base: string) => {
  const a = parseInt(base.slice(1), 16), b = 0x3f51b5;
  const mix = (sh: number) => Math.round((((a >> sh) & 255) + ((b >> sh) & 255)) / 2).toString(16).padStart(2, "0");
  return `#${mix(16)}${mix(8)}${mix(0)}`;
};
const paintSupport = (svg: string, base: string | null) => paint(svg, supportOf(base ?? DEFAULT_TINT));

const urlOf = (kind: Kind) => {
  let url = urls.get(kind);
  if (!url) {
    url = toUrl(SUPPORT.has(kind) ? paintSupport(SVGS[kind], painted ?? null) : paint(SVGS[kind], painted ?? null));
    urls.set(kind, url);
  }
  return url;
};

// A null color keeps the icons exactly as drawn.
export function setIconColor(base: string | null, text = ink): void {
  if (base === painted && text === ink) return;
  painted = base;
  ink = text;
  urls.clear();
  // A system theme change draws nothing again, so the media icons already on screen are swapped here.
  for (const img of document.querySelectorAll<HTMLImageElement>("img[data-media]")) img.src = mediaUrl(img.dataset.media ?? "") ?? img.src;
  document.documentElement.style.setProperty("--icon-tint", base ?? DEFAULT_TINT);
}

// A folder in Downloads follows no storage rule, so it never gets the barred icon of a node that takes no files.
// Support folders show what they hold with a corner badge; the padlock is left for a locked type with no badge.
const lockedKind = (n: TreeNode): Kind => {
  const base = n.nodeType?.base ?? "";
  return base in SVGS ? (base as Kind) : "locked";
};

const kindOf = (n: TreeNode, open: boolean): Kind =>
  inSystem(n.relParts) ? (open ? "open" : "folder") : n.linked ? "lnk" : n.locked ? lockedKind(n) : isWorknode(n) ? (n.isGit ? "wkbGit" : "wkb") : n.isGit ? "git" : n.flags.includes("data") ? (open ? "open" : "folder") : open ? "openNoflag" : "noflag";

// The global media and templates folders at the root show the same icons as their side panel shortcuts.
const MEDIA_SVGS: Record<string, string> = { REC: recordingsSvg, SS: screenshotsSvg, TPL: templatesSvg };
// Their lines take the text color and marked parts the folder color, as an image cannot read the page styles.
const mediaUrl = (base: string): string | undefined => {
  const svg = MEDIA_SVGS[base];
  if (!svg) return undefined;
  const key = `media-${base}`;
  let url = urls.get(key);
  if (!url) {
    const tint = painted ?? DEFAULT_TINT;
    url = toUrl(svg.replace('color="#fff"', `color="${ink}"`).replace(/(<svg[^>]*>)/, `$1<style>.tint{stroke:${tint};color:${tint}}</style>`));
    urls.set(key, url);
  }
  return url;
};

// Files show the shell's icon for their type, or the generic page where no native icon exists.
export const folderIcon = (n: TreeNode, open = false) => {
  if (painted === undefined) setIconColor(null);
  // Shortcuts get the review-link arrow, which reads better than the shell's blank page for a .lnk.
  const shortcut = n.file && n.name.toLowerCase().endsWith(".lnk");
  const media = !n.file && n.relParts.length === 1 ? mediaUrl(n.nodeType?.base ?? "") : undefined;
  const src = media ?? (shortcut ? urlOf("lnk") : n.file ? (nativeImage(n, false) ?? fileUrl) : urlOf(kindOf(n, open)));
  const locked = !n.file && !n.linked && n.locked;
  const icon = el("img", { class: "icon", src, alt: locked ? LOCKED_LABEL : "", width: "16", height: "16", draggable: "false" });
  if (media) icon.dataset.media = n.nodeType?.base;
  if (n.file && !shortcut && imagePending(n, false)) watchImage(icon, n, false);
  return icon;
};

// A search hit past the loaded levels has only its name, so the icon is guessed from the naming convention.
export const nameIcon = (name: string) =>
  el("img", { class: "icon", src: urlOf(/^[A-Z]{2}\.\d+_/.test(name) ? "wkb" : "folder"), alt: "", width: "16", height: "16", draggable: "false" });

// Folders that do not exist yet, such as the projects a sort would make, have only their kind.
export const kindIcon = (kind: "wkb" | "folder" | "lnk") => el("img", { class: "icon", src: urlOf(kind), alt: "", width: "16", height: "16", draggable: "false" });
