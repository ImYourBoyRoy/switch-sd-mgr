// ./src/lib/nativeSelection.ts
/**
 * The pure rules of choosing rows the way a file manager does: which rows a click, a Ctrl-click or a Shift-click chooses, where an arrow key moves the focus, and what Ctrl+A covers.
 * Rows are named by id and listed in the order they are read on screen (the whole list, also the rows a windowed list has not drawn). No screen state lives here.
 */

export type NavKey = "ArrowUp" | "ArrowDown" | "ArrowLeft" | "ArrowRight" | "Home" | "End" | "PageUp" | "PageDown";

export const NAV_KEYS: readonly string[] = ["ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight", "Home", "End", "PageUp", "PageDown"];

export function isNavKey(key: string): key is NavKey {
  return NAV_KEYS.includes(key);
}

/** The rows from `from` to `to`, both included, in reading order. A `from` that is not listed (nothing clicked yet) gives just `to`; a `to` that is not listed gives nothing. */
export function rangeBetween(ids: readonly string[], from: string | null, to: string): string[] {
  const b = ids.indexOf(to);
  if (b < 0) return [];
  const a = from === null ? -1 : ids.indexOf(from);
  if (a < 0) return [to];
  return ids.slice(Math.min(a, b), Math.max(a, b) + 1);
}

export interface ClickMods {
  /** Shift: choose the whole run from the last row touched to this one. */
  shift: boolean;
  /** Ctrl (or Command on a Mac): choose or unchoose just this row. */
  toggle: boolean;
}

export interface ClickResult {
  selected: Set<string>;
  /** The row the next Shift-click counts from. */
  anchor: string;
}

/**
 * What a click on a row does to the choice while choosing. A Shift-click adds the run (it never unchooses: tick the run, untick one by one); a Ctrl-click flips one row; a plain
 * click in choosing mode also flips one row (the screen's own "Select" mode). A row that cannot be chosen (`canSelect` false) is never added.
 */
export function clickSelection(options: { ids: readonly string[]; selected: ReadonlySet<string>; anchor: string | null; id: string; mods: ClickMods; canSelect?: (id: string) => boolean }): ClickResult {
  const { ids, selected, anchor, id, mods, canSelect = () => true } = options;
  const next = new Set(selected);
  if (mods.shift) {
    for (const row of rangeBetween(ids, anchor, id)) if (canSelect(row)) next.add(row);
    return { selected: next, anchor: anchor !== null && ids.includes(anchor) ? anchor : id };
  }
  if (next.has(id)) next.delete(id);
  else if (canSelect(id)) next.add(id);
  return { selected: next, anchor: id };
}

/** Every row Ctrl+A covers: all that can be chosen, in reading order. */
export function allSelectable(ids: readonly string[], canSelect: (id: string) => boolean = () => true): string[] {
  return ids.filter(canSelect);
}

/** The choice without the rows that are no longer listed (the same set when nothing was dropped). */
export function pruneChoice(selected: ReadonlySet<string>, ids: readonly string[]): ReadonlySet<string> {
  const known = new Set(ids);
  const kept = [...selected].filter((id) => known.has(id));
  return kept.length === selected.size ? selected : new Set(kept);
}

/** How many rows a PageUp or PageDown moves. */
export const PAGE_ROWS = 8;

/**
 * Where an arrow key (or Home, End, PageUp, PageDown) moves the focus. `columns` is how many rows sit side by side (pictures: several, a list: one); Left and Right only move in a
 * grid, so a list leaves them alone (null). Up and Down keep the column; at the ends the focus stays put. With no row focused yet the first key lands on the first row.
 */
export function moveFocus(ids: readonly string[], current: string | null, key: NavKey, columns = 1): string | null {
  if (ids.length === 0) return null;
  const at = current === null ? -1 : ids.indexOf(current);
  if (at < 0) return key === "End" ? ids[ids.length - 1] : ids[0];
  const cols = Math.max(1, columns);
  const last = ids.length - 1;
  let to = at;
  switch (key) {
    case "ArrowDown":
      to = at + cols <= last ? at + cols : at;
      break;
    case "ArrowUp":
      to = at - cols >= 0 ? at - cols : at;
      break;
    case "ArrowRight":
      if (cols === 1) return null;
      to = Math.min(last, at + 1);
      break;
    case "ArrowLeft":
      if (cols === 1) return null;
      to = Math.max(0, at - 1);
      break;
    case "Home":
      to = 0;
      break;
    case "End":
      to = last;
      break;
    case "PageDown":
      to = Math.min(last, at + PAGE_ROWS * cols);
      break;
    case "PageUp":
      to = Math.max(0, at - PAGE_ROWS * cols);
      break;
  }
  return ids[to];
}
