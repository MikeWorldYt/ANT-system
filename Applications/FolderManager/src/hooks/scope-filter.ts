// Finds the folders and files under the bar's folder whose name holds the typed words, and hands them to the in-folder filter.
import { searchDisk, searchFiles, searchNodes } from "../services/ipc/api";
import { reportError } from "../components/organisms/bars/status-line";
import { currentFilter, setHits } from "../services/store/scope-filter";
import { findNode, keyOf, notify } from "../services/store/state";
import { loadPath } from "../services/store/virtual";

export async function runScopeFilter(): Promise<void> {
  const filter = currentFilter();
  if (!filter || filter.terms.length === 0) return;
  const mine = ++filter.run;
  filter.searching = true;
  notify();
  const { terms, scope } = filter;
  const query = `in:"/${scope}" ${terms.map((t) => `"${t}"`).join(" ")}`;
  try {
    // Plain folders that are not tree nodes only turn up in the disk walk.
    const onDisk: string[][] = [];
    const [folders, files] = await Promise.all([searchNodes(query), searchFiles(query), searchDisk(query, (parts) => onDisk.push(parts))]).then(([f, h]) => [f, h] as const);
    if (mine !== filter.run) return;
    // The name decides, not the path above it, and the folder itself is no hit of its own search.
    const keys = [...new Set([...folders, ...onDisk, ...files.map((hit) => [...hit.folder, hit.name])].map(keyOf))].filter((key) => {
      const name = (key.split("/").pop() ?? "").toLowerCase();
      return key.startsWith(`${scope}/`) && terms.every((t) => name.includes(t));
    });
    for (const key of keys) await loadPath(key.split("/"));
    if (mine !== filter.run) return;
    setHits(filter, keys.filter((key) => findNode(key.split("/")) !== null));
  } catch (e) {
    if (mine !== filter.run) return;
    filter.searching = false;
    notify();
    reportError("error", e, "Search in folder");
  }
}
