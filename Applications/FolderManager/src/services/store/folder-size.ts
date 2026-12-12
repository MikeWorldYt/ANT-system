// Session cache of folder totals the backend walks in the background; a folder has no size in its listing.
const sizes = new Map<string, number>();
// Keys whose cached total was read since the last change; an older total still shows until the new one arrives.
const fresh = new Set<string>();
const asked = new Set<string>();
// Bumped by every stored total, so a list sorted by size knows to sort again.
let version = 0;

export const folderSizeOf = (key: string): number | null => sizes.get(key) ?? null;

export const sizesVersion = (): number => version;

// Folders worth asking for: not yet read and not already being walked.
export function needSizes(keys: string[]): string[] {
  const need = keys.filter((k) => !fresh.has(k) && !asked.has(k));
  need.forEach((k) => asked.add(k));
  return need;
}

export function storeSize(key: string, bytes: number): void {
  sizes.set(key, bytes);
  version++;
  // A total from a walk started before the last change shows but does not count as read.
  if (asked.delete(key)) fresh.add(key);
}

export function forgetAsked(keys: string[]): void {
  keys.forEach((k) => asked.delete(k));
}

export const stillAsked = (keys: string[]): string[] => keys.filter((k) => asked.has(k));

// Without `touched` every total is dropped; with it only those folders and their ancestors, since a change adds up the whole path.
export function invalidateSizes(touched?: string[][]): void {
  if (!touched) {
    fresh.clear();
    asked.clear();
    return;
  }
  for (const parts of touched) {
    for (let i = 1; i <= parts.length; i++) {
      const key = parts.slice(0, i).join("/");
      fresh.delete(key);
      asked.delete(key);
    }
  }
}
