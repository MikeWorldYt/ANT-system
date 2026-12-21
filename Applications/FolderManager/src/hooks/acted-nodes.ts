// Commands on the marked items, shared by the side panel and the shortcuts so both read a selection the same way.
import { actedNodes } from "../services/store/state";
import { remove, removeDownloads, removeMany, setFavorite } from "./ops";
import { allInSystem } from "../services/store/system-folders";
import { inSystem, type NodeActions } from "../services/ipc/types";

// Only delete has a batch form so far; every other command needs exactly one item.
export function canActOn(action: keyof NodeActions): boolean {
  const nodes = actedNodes();
  if (action === "delete" && allInSystem(nodes)) return true;
  if (action === "delete" && nodes.length > 1) return !nodes.some((n) => inSystem(n.relParts));
  return nodes.length === 1 && !!nodes[0]?.actions[action];
}

export function favoriteActed(): void {
  const node = actedNodes()[0];
  if (node && canActOn("favorite")) void setFavorite(node, !node.favorite);
}

export function deleteActed(): void {
  const nodes = actedNodes();
  if (!canActOn("delete")) return;
  if (allInSystem(nodes)) void removeDownloads(nodes);
  else if (nodes.length > 1) void removeMany(nodes);
  else if (nodes[0]) void remove(nodes[0]);
}