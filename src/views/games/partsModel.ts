// ./src/views/games/partsModel.ts
/**
 * The extras of one game as a list people can search, filter, sort and select: pure functions over the engine's parts
 * (no names or numbers are worked out here: they come from the engine, see core/titlenames.rs). A game can have 100 or more.
 */
import { extraName } from "../../api/partLabel";
import type { GamePart } from "../../api/types";

export type ExtraSort = "number" | "name" | "size";
export type ExtraState = "all" | "installed" | "archived";

export interface ExtraRow {
  part: GamePart;
  /** The number shown ("Extra 3"): the engine's, else the position in the order the engine sent. */
  number: number;
  /** The name, or the stand-in ("Extra 3 (…b003)"). */
  label: string;
  archived: boolean;
}

export function extraRows(parts: readonly GamePart[]): ExtraRow[] {
  return parts
    .filter((p) => p.kind === "extra")
    .map((part, index) => ({ part, number: part.number ?? index + 1, label: extraName(part, part.number ?? index + 1), archived: part.archived === true }));
}

const same = (a: string, b: string) => a.toLowerCase().includes(b);

/** Search by name, number ("3", "extra 3"), title id (any part of it) or the end of the id. */
export function filterExtras(rows: readonly ExtraRow[], query: string, state: ExtraState): ExtraRow[] {
  const q = query.trim().toLowerCase();
  return rows.filter((row) => {
    if (state === "installed" && row.archived) return false;
    if (state === "archived" && !row.archived) return false;
    if (q === "") return true;
    return same(row.label, q) || same(row.part.titleId, q) || same(`extra ${row.number}`, q) || String(row.number) === q;
  });
}

export function sortExtras(rows: readonly ExtraRow[], sort: ExtraSort): ExtraRow[] {
  const byNumber = (a: ExtraRow, b: ExtraRow) => a.number - b.number || a.part.titleId.localeCompare(b.part.titleId);
  const copy = [...rows];
  if (sort === "size") return copy.sort((a, b) => b.part.sizeBytes - a.part.sizeBytes || byNumber(a, b));
  if (sort === "name") {
    // Named extras first, in alphabetical order; the ones nothing could name follow in number order.
    return copy.sort((a, b) => {
      const an = a.part.name ?? "";
      const bn = b.part.name ?? "";
      if (an && bn) return an.localeCompare(bn, undefined, { sensitivity: "base" }) || byNumber(a, b);
      if (an) return -1;
      if (bn) return 1;
      return byNumber(a, b);
    });
  }
  return copy.sort(byNumber);
}

export interface ExtrasSummary {
  count: number;
  installed: number;
  archived: number;
  /** Size of the extras that have files. */
  sizeBytes: number;
  named: number;
}

export function summariseExtras(rows: readonly ExtraRow[]): ExtrasSummary {
  const summary: ExtrasSummary = { count: rows.length, installed: 0, archived: 0, sizeBytes: 0, named: 0 };
  for (const row of rows) {
    if (row.archived) summary.archived += 1;
    else {
      summary.installed += 1;
      summary.sizeBytes += row.part.sizeBytes;
    }
    if (row.part.name) summary.named += 1;
  }
  return summary;
}

/** Title ids of the extras with files (what "Remove all extras" takes out). */
export const installedIds = (rows: readonly ExtraRow[]): string[] => rows.filter((r) => !r.archived).map((r) => r.part.titleId);
