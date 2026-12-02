// Motion of the navigation tree: a first-load cascade, folders that grow open and shrink shut, turning carets and a highlight that glides.
import { CASCADE_ROWS, growBox, GROW_MS, reducedMotion, shrinkBox, staggerReveal, STEP_MS, WIPE_MS } from "../../../services/motion";

const GLIDE_MS = 150;
const GLIDE_ROWS = 10;
// Past this a cascade and a growth have surely ended, so nothing is carried over.
const CARRY_MS = CASCADE_ROWS * STEP_MS + WIPE_MS + GROW_MS;

// A line of the tree: its element and the lines hung on it, and whether its folder is open (null when it holds no caret).
export interface Part {
  id: string;
  nodes: HTMLElement[];
  open: boolean | null;
}

interface Reveal {
  id: string;
  row: HTMLElement;
}

// Rows that arrive together, inside a growing box or (box null) as plain rows.
interface Group {
  rows: Reveal[];
  box: HTMLElement | null;
}

// `k` is the row's place in its cascade.
interface Arrival {
  at: number;
  grow: boolean;
  k: number;
}

interface Turn {
  at: number;
  open: boolean;
}

interface Glide {
  id: string;
  dy: number;
  at: number;
  ms: number;
}

const group = (nodes: HTMLElement[]): HTMLElement => {
  const box = document.createElement("div");
  box.className = "tree-group";
  box.append(...nodes);
  return box;
};

// The old rows stand in while they shrink; they go inert and lose their ids so they take no clicks and row ids stay unique.
function ghost(nodes: HTMLElement[]): HTMLElement {
  for (const n of nodes) {
    n.removeAttribute("id");
    n.classList.remove("dd-reveal");
  }
  const box = group(nodes);
  box.inert = true;
  box.setAttribute("aria-hidden", "true");
  return box;
}

export function createTreeMotion() {
  let last: Part[] | null = null;
  let shown: { id: string; row: HTMLElement } | null = null;
  let top: number | null = null;
  let glide: Glide | null = null;
  // A folder opens through two renders a few milliseconds apart (open, then loaded), and each rebuilds every row, so what is still playing is carried over by id.
  let arriving = new Map<string, Arrival>();
  let turned = new Map<string, Turn>();
  let groups: Group[] = [];
  let leaving: HTMLElement[] = [];
  let turning: { id: string; row: HTMLElement; open: boolean; at: number | null }[] = [];

  // Call with the old tree still mounted: returns the children to mount and queues what `play` animates.
  function arrange(parts: Part[]): Node[] {
    const prev = last;
    last = parts.length > 0 ? parts : null;
    top = shown?.row.isConnected ? shown.row.offsetTop : null;
    groups = [];
    leaving = [];
    turning = [];
    const clock = performance.now();
    for (const [id, a] of arriving) if (clock - a.at > CARRY_MS) arriving.delete(id);
    const reveal = (p: Part): Reveal | null => (p.nodes[0] ? { id: p.id, row: p.nodes[0] } : null);
    const flat = (): Node[] => parts.flatMap((p) => p.nodes);
    const had = new Set(prev?.map((p) => p.id));
    // Nothing kept from before is a first load or a new storage: its rows cascade in, with no box to grow.
    if (prev === null || !parts.some((p) => had.has(p.id))) {
      groups = [{ rows: parts.flatMap((p) => reveal(p) ?? []), box: null }];
      return flat();
    }
    const now = new Set(parts.map((p) => p.id));
    const before = new Map(prev.map((p) => [p.id, p]));
    for (const p of parts) {
      const was = before.get(p.id);
      const row = p.nodes[0];
      if (!row || p.open === null) continue;
      const turn = turned.get(p.id);
      if (was && was.open !== null && was.open !== p.open) turning.push({ id: p.id, row, open: p.open, at: null });
      else if (turn && turn.open === p.open && clock - turn.at < GLIDE_MS) turning.push({ id: p.id, row, open: p.open, at: turn.at });
    }
    // A folder that just opened brings its whole subtree in as new, whether or not those rows were drawn before.
    const forced = new Set<string>();
    const levelOf = (p: Part): number => Number(p.nodes[0]?.getAttribute("aria-level") ?? 1);
    parts.forEach((p, i) => {
      if (p.open !== true || before.get(p.id)?.open !== false) return;
      for (let j = i + 1; j < parts.length; j++) {
        const next = parts[j];
        if (!next || levelOf(next) <= levelOf(p)) break;
        forced.add(next.id);
      }
    });
    // Rows of a first load that is still cascading keep cascading.
    const unfinished = parts.filter((p) => arriving.get(p.id)?.grow === false && had.has(p.id)).flatMap((p) => reveal(p) ?? []);
    if (unfinished.length > 0) groups.push({ rows: unfinished, box: null });
    // A run of removed lines hangs on the last kept line above it, so it shrinks where it stood.
    const ghosts = new Map<string | null, HTMLElement[]>();
    let anchor: string | null = null;
    let gone: HTMLElement[] = [];
    const flush = (): void => {
      if (gone.length === 0) return;
      const box = ghost(gone);
      leaving.push(box);
      ghosts.set(anchor, [...(ghosts.get(anchor) ?? []), box]);
      gone = [];
    };
    for (const p of prev) {
      if (now.has(p.id)) {
        flush();
        anchor = p.id;
      } else {
        // A folder that closes forgets its rows, so opening it again counts as new.
        arriving.delete(p.id);
        turned.delete(p.id);
        gone.push(...p.nodes);
      }
    }
    flush();
    const out: Node[] = [...(ghosts.get(null) ?? [])];
    let run: HTMLElement[] = [];
    let rows: Reveal[] = [];
    const close = (): void => {
      if (run.length === 0) return;
      const box = group(run);
      groups.push({ rows, box });
      out.push(box);
      run = [];
      rows = [];
    };
    for (const p of parts) {
      // A box still growing is rebuilt as a run again, so it is not cut short.
      if (had.has(p.id) && !forced.has(p.id) && arriving.get(p.id)?.grow !== true) {
        close();
        out.push(...p.nodes);
      } else {
        run.push(...p.nodes);
        const r = reveal(p);
        if (r) rows.push(r);
      }
      const after = ghosts.get(p.id);
      if (after) {
        close();
        out.push(...after);
      }
    }
    close();
    return out;
  }

  // Call once the new children are mounted and scrolled; `current` is the highlighted row.
  function play(scroller: HTMLElement | null, current: { id: string; row: HTMLElement } | null): void {
    const now = performance.now();
    const steady = !groups.some((g) => g.box) && leaving.length === 0;
    const changed = shown?.id !== current?.id;
    const oldTop = top;
    shown = current;
    const nextArriving = new Map<string, Arrival>();
    const nextTurned = new Map<string, Turn>();
    if (!reducedMotion()) {
      for (const { rows, box } of groups) {
        const old = rows.map((r) => arriving.get(r.id));
        rows.forEach((r, i) => {
          const was = old[i];
          const k = was?.k ?? i;
          if (box || k < CASCADE_ROWS) nextArriving.set(r.id, { at: was?.at ?? now, grow: box !== null, k });
          const played = was ? now - was.at : 0;
          if (k >= CASCADE_ROWS || played > k * STEP_MS + WIPE_MS) return;
          staggerReveal([r.row], k, "dd-reveal");
          if (was) r.row.style.setProperty("--played", `${played}ms`);
        });
        if (!box) continue;
        const resumed = old.every((o) => o !== undefined);
        const elapsed = resumed && old[0] ? now - old[0].at : 0;
        if (!resumed) growBox(box);
        else if (elapsed < GROW_MS) growBox(box, { height: `${box.getBoundingClientRect().height * (elapsed / GROW_MS)}px`, paddingTop: "0px", paddingBottom: "0px" });
      }
      for (const box of leaving) shrinkBox(box, () => box.remove());
      for (const { id, row, open, at } of turning) {
        const left = at === null ? 1 : 1 - (now - at) / GLIDE_MS;
        row.querySelector(".caret .gui-icon")?.animate({ transform: [`rotate(${(open ? -90 : 90) * left}deg)`, "none"] }, { duration: GLIDE_MS * left, easing: "ease-out" });
        nextTurned.set(id, { at: at ?? now, open });
      }
    }
    arriving = nextArriving;
    turned = nextTurned;
    if (reducedMotion()) return;
    if (!current || !steady) {
      glide = null;
      return;
    }
    let dy = 0;
    let ms = GLIDE_MS;
    if (changed && oldTop !== null) {
      dy = oldTop - current.row.offsetTop;
      const h = current.row.offsetHeight;
      const view = scroller?.getBoundingClientRect();
      const at = current.row.getBoundingClientRect().top;
      const visible = (y: number): boolean => view !== undefined && y + h > view.top && y < view.bottom;
      if (Math.abs(dy) > GLIDE_ROWS * h || !visible(at) || !visible(at + dy)) dy = 0;
    } else if (!changed && glide && glide.id === current.id) {
      // A re-render mid-glide picks it up where it was instead of snapping to the end.
      const left = 1 - (now - glide.at) / glide.ms;
      if (left > 0.05) {
        dy = glide.dy * left;
        ms = glide.ms * left;
      }
    }
    glide = dy === 0 ? null : { id: current.id, dy, at: now, ms };
    if (dy !== 0) current.row.animate({ transform: [`translateY(${dy}px)`, "none"] }, { duration: ms, easing: "ease-out", pseudoElement: "::before" });
  }

  return { arrange, play };
}
