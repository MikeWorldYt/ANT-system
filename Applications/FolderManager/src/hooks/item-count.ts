// How many nodes and files of the user's a folder holds, read only while its tooltip is up so browsing never pays for it.
import { streamChildren } from "../services/ipc/api";
import { listed } from "../services/store/state";
import { isSupportNode } from "../services/store/node-info";
import { plural } from "../services/plural";
import type { TreeNode } from "../services/ipc/types";

const MAX_ITEMS = 999;
const folders = new WeakMap<Element, TreeNode>();

// Support folders and hidden entries (desktop.ini, .ant) are not content; the links of 998.Review are all it has, so they count.
const isContent = (n: TreeNode): boolean => !n.concealed && (n.linked || !isSupportNode(n));

export function countOnHover(item: Element, n: TreeNode): void {
  if (!n.file && !n.ghost) folders.set(item, n);
}

// Calls `done` with the label and returns a cancel; null when the element is not a folder.
export function countItems(item: Element, done: (label: string) => void): (() => void) | null {
  const n = folders.get(item);
  if (!n) return null;
  let nodes = 0;
  let files = 0;
  const word = (): string => (files === 0 ? "node" : nodes === 0 ? "file" : "item");
  let open = true;
  const listing = streamChildren(n.relParts, (batch) => {
    for (const c of listed(batch).filter(isContent)) c.file ? files++ : nodes++;
    if (!open || nodes + files <= MAX_ITEMS) return;
    stop();
    done(`${MAX_ITEMS}+ ${word()}s`);
  });
  const stop = (): void => {
    if (!open) return;
    open = false;
    listing.cancel();
  };
  listing.done.then(
    (all) => {
      if (!open || all === null) return;
      open = false;
      done(nodes + files === 0 ? "Empty" : plural(nodes + files, word()));
    },
    (e: unknown) => {
      open = false;
      console.warn("Folder items not counted", e);
    },
  );
  return stop;
}
