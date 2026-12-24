// ./src/views/homebrew/selectionModel.ts
/**
 * The pure side of choosing several things on the Homebrew screen: which actions a row can be part of (Install, Update, Reinstall, Remove), how a list of rows is
 * "none, some or all" chosen (the header checkbox), which rows a shift-click covers, what a selection is made of (so the bar shows only the actions that apply, each with its
 * count), and how a selection loses the things that are no longer listed after the card is read again. Nothing here reads the card or talks to the engine: the engine decides
 * what a plan does; this only says which ids go into which request.
 *
 * Rules (docs/UX.md, Homebrew): the start-up files (Atmosphere, Hekate) can only be chosen to update (never removed, never part of a bulk install: the firmware and the
 * start-up files have their own flows); an app that is not in any list (added by the person) is never chosen, so it is never changed; an app that is newer than every list
 * is never offered a reinstall (that would be going backwards); a thing the card's record says to leave alone can be removed but is never updated or reinstalled.
 */
import type { HomebrewRow } from "./homebrewModel";
import { rowKey } from "./homebrewModel";

export type BulkAction = "install" | "update" | "reinstall" | "remove";

/** The order the bar offers them in. Update and Install are what a person came for; Reinstall is for being sure; Remove is last and never the filled button. */
export const BULK_ORDER: BulkAction[] = ["update", "install", "reinstall", "remove"];

/** What a row can be part of when it is chosen. An empty list: the row has no checkbox. */
export function actionsOf(row: HomebrewRow): BulkAction[] {
  if (row.kind === "startup") return row.item.status === "behind" && !row.item.left_alone ? ["update"] : [];
  const app = row.app;
  if (app.status === "by_hand") return [];
  if (app.status === "not_installed") return ["install"];
  if (app.installed === null) return [];
  if (app.left_alone) return ["remove"];
  if (app.status === "behind") return ["update", "remove"];
  // On the card and not behind: current, unclear, or a payload with no readable version. Reinstalling needs a newest version to put there, and is never offered for a card that is newer.
  const reinstall = app.latest !== null && app.status !== "ahead";
  return reinstall ? ["reinstall", "remove"] : ["remove"];
}

export const isSelectable = (row: HomebrewRow): boolean => actionsOf(row).length > 0;

/** The ids of the rows that can be chosen, in the order they are given. */
export function selectableIds(rows: readonly HomebrewRow[]): string[] {
  return rows.filter(isSelectable).map(rowKey);
}

export type Selection = ReadonlySet<string>;

export const NOTHING: Selection = new Set<string>();

export function toggled(selection: Selection, id: string): Selection {
  const next = new Set(selection);
  if (next.has(id)) next.delete(id);
  else next.add(id);
  return next;
}

/** Chooses (or with `on` false, unchooses) all of these ids at once: the header checkbox of a list. */
export function withMany(selection: Selection, ids: readonly string[], on: boolean): Selection {
  const next = new Set(selection);
  for (const id of ids) {
    if (on) next.add(id);
    else next.delete(id);
  }
  return next;
}

/** How much of a list is chosen: the header checkbox is ticked, half-ticked (indeterminate) or empty. An empty list is `none`. */
export function listState(ids: readonly string[], selection: Selection): "none" | "some" | "all" {
  const chosen = ids.filter((id) => selection.has(id)).length;
  return chosen === 0 ? "none" : chosen === ids.length ? "all" : "some";
}

/** The ids a shift-click covers: from the last one clicked to this one, both included, in the order the rows are on screen. An id that is not on screen gives just the clicked one. */
export function rangeIds(order: readonly string[], from: string | null, to: string): string[] {
  const a = from === null ? -1 : order.indexOf(from);
  const b = order.indexOf(to);
  if (a < 0 || b < 0) return [to];
  return order.slice(Math.min(a, b), Math.max(a, b) + 1);
}

/** After the card is read again: the choice keeps what is still listed and drops the rest (the same set when nothing was dropped, so nothing re-renders for nothing). */
export function pruned(selection: Selection, listed: Iterable<string>): Selection {
  const known = new Set(listed);
  const kept = [...selection].filter((id) => known.has(id));
  return kept.length === selection.size ? selection : new Set(kept);
}

export interface BulkSummary {
  /** How many things are chosen (and still on the card's list). */
  count: number;
  /** The ids that go with each action. A thing can be in two (an app that is behind can be updated or removed). */
  ids: Record<BulkAction, string[]>;
}

/** What a choice is made of, read from every row that is listed (also the ones a filter hides: they are still chosen). */
export function summarize(rows: readonly HomebrewRow[], selection: Selection): BulkSummary {
  const ids: Record<BulkAction, string[]> = { install: [], update: [], reinstall: [], remove: [] };
  let count = 0;
  for (const row of rows) {
    const id = rowKey(row);
    if (!selection.has(id)) continue;
    const actions = actionsOf(row);
    if (actions.length === 0) continue;
    count += 1;
    for (const action of actions) ids[action].push(id);
  }
  return { count, ids };
}

export interface BarAction {
  action: BulkAction;
  count: number;
  ids: string[];
  /** The one most obvious next step (the filled button); Remove is never it. */
  primary: boolean;
}

/** Only the actions that apply to this choice, each with how many things it touches. The first of Update, Install, Reinstall is the filled one. */
export function barActions(summary: BulkSummary): BarAction[] {
  const list = BULK_ORDER.filter((action) => summary.ids[action].length > 0);
  const lead = list.find((action) => action !== "remove");
  return list.map((action) => ({ action, count: summary.ids[action].length, ids: summary.ids[action], primary: action === lead }));
}

/** How many chosen things are not on screen (a filter, a search or a folded list hides them): the bar says so, so nothing is changed unseen. */
export function hiddenCount(chosen: Selection, visible: readonly string[]): number {
  const shown = new Set(visible);
  return [...chosen].filter((id) => !shown.has(id)).length;
}
