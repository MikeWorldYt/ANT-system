// Runs one Advanced Search apart from its tab: each folder or file is added as soon as its path is loaded, and the tab shows them when it is on screen.
import { searchDisk, searchFiles, searchNodes } from "../services/ipc/api";
import { isShown, setSearchTerm, type SearchJob } from "../services/store/advanced-search";
import { loadPath } from "../services/store/virtual";
import { findNode, keyOf, notify, state } from "../services/store/state";
import { reportError } from "../components/organisms/bars/status-line";

// Starts a search for the typed query in the tab on screen; false when it holds nothing to look for.
export function runSearch(query: string): boolean {
  const job = setSearchTerm(query);
  if (!job.term) return false;
  startSearch(job);
  state.virtualKeys = [];
  notify();
  return true;
}

export function startSearch(job: SearchJob): void {
  job.started = true;
  job.running = true;
  job.keys = [];
  const seen = new Set<string>();
  let queued = false;
  // Many hits land close together, so the views redraw once per frame at most, and only while this search's tab is open.
  const refresh = () => {
    if (queued) return;
    queued = true;
    requestAnimationFrame(() => {
      queued = false;
      if (isShown(job) && state.virtual === "search") {
        state.virtualKeys = [...job.keys];
        notify();
      }
    });
  };
  // Paths load one after another, so the tree is never filled by two at once.
  let chain = Promise.resolve();
  const add = (paths: string[][]) => {
    chain = chain.then(async () => {
      for (const parts of paths) {
        if (job.paused) await new Promise<void>((resolve) => (job.resume = resolve));
        const key = keyOf(parts);
        if (seen.has(key)) continue;
        seen.add(key);
        await loadPath(parts);
        if (findNode(parts)) job.keys.push(key);
        refresh();
      }
    });
  };
  const folders = searchNodes(job.term)
    .then(add)
    .then(() => searchDisk(job.term, (parts) => add([parts])));
  const files = searchFiles(job.term).then((hits) => add(hits.map((hit) => [...hit.folder, hit.name])));
  refresh();
  Promise.all([folders, files])
    .then(() => chain)
    .catch((e: unknown) => reportError("error", e, "Advanced search"))
    .finally(() => {
      job.running = false;
      refresh();
    });
}
