// Each Advanced Search tab owns one search: its term, what it found so far and whether it still runs, even while the tab is in the background.
export interface SearchJob {
  term: string;
  keys: string[];
  running: boolean;
  started: boolean;
  paused: boolean;
  // Called once when a paused search resumes, so the held hits flow again.
  resume: (() => void) | null;
}

const newJob = (term: string): SearchJob => ({ term: term.trim(), keys: [], running: false, started: false, paused: false, resume: null });

// The search of the tab on screen.
let current: SearchJob = newJob("");

export const currentSearch = (): SearchJob => current;

export const searchTerm = (): string => current.term;

export const searching = (): boolean => current.running;

// Pausing holds the hits the walk sends; the walk itself keeps reading the disk until it ends.
export function togglePause(job: SearchJob): void {
  job.paused = !job.paused;
  if (job.paused) return;
  job.resume?.();
  job.resume = null;
}

// A new term starts a new job, so the old one keeps running unseen and its late results go nowhere.
export function setSearchTerm(term: string): SearchJob {
  current = newJob(term);
  return current;
}

export const createSearch = (term: string): SearchJob => newJob(term);

export function showSearch(job: SearchJob | null | undefined): void {
  current = job ?? newJob("");
}

export const isShown = (job: SearchJob): boolean => job === current;
