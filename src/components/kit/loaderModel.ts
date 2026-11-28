// ./src/components/kit/loaderModel.ts
/**
 * The state behind every loading scene: what has been done, what has been found, and the plain sentences that say so.
 * Pure functions (tested without a browser) plus a few small hooks: a snapshot that accumulates progress events, a throttled text for the
 * screen-reader live region, and the two environment switches (reduced motion, window hidden). Nothing here draws anything.
 */
import { createContext, useContext, useEffect, useRef, useState } from "react";
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import type { Discovery, DiscoveryResult, JobProgress } from "../../api/types";
import { useGamesApi } from "../../api/gamesApi";

export type LoaderScene = "card" | "library" | "updates" | "stages" | "bar";

/** What can be found on a card, in the order the scene fills its segments. */
export const CARD_KINDS = ["homebrew", "games", "saves", "emummc", "other"] as const;
export type CardKind = (typeof CARD_KINDS)[number];
/** A segment of the card: a category, or `scan` while the engine reports progress but not yet what it found. */
export type PipKind = CardKind | "scan";
export const CARD_PIPS = 48;

export const LIBRARY_KEYS = ["games", "updates", "extras"] as const;
export const UPDATE_KEYS = ["upToDate", "updates", "missing"] as const;
export const LIBRARY_TILES = 18;
export const UPDATE_CELLS = 24;
/** The scenes keep only the most recent things found: hundreds of titles never mean hundreds of elements. */
export const RECENT_LIMIT = 24;

export interface LoaderSnapshot {
  stage: string;
  message: string;
  done: number | null;
  total: number | null;
  found: Record<string, number>;
  discovered: Discovery[];
  /** The sentence of each numbered step seen so far (`step-0`, `step-1` ...), so the stage scene can name them. */
  steps: Record<number, string>;
}

export const EMPTY_SNAPSHOT: LoaderSnapshot = { stage: "", message: "", done: null, total: null, found: {}, discovered: [], steps: {} };

/** Folds one progress event into the snapshot. Counts are absolute (the newest wins); discoveries accumulate, newest last. */
export function mergeProgress(previous: LoaderSnapshot, event: JobProgress): LoaderSnapshot {
  const stepMatch = /^step-(\d+)$/.exec(event.stage);
  const seen = new Set(previous.discovered.map((d) => d.id));
  const added = (event.discovered ?? []).filter((d) => !seen.has(d.id));
  return {
    stage: event.stage,
    message: event.message || previous.message,
    done: typeof event.done === "number" ? event.done : previous.done,
    total: typeof event.total === "number" && event.total > 0 ? event.total : event.total === 0 ? null : previous.total,
    found: event.found ? { ...previous.found, ...event.found } : previous.found,
    discovered: added.length > 0 ? [...previous.discovered, ...added].slice(-RECENT_LIMIT) : previous.discovered,
    steps: stepMatch && event.message ? { ...previous.steps, [Number(stepMatch[1])]: event.message } : previous.steps,
  };
}

export function snapshotOf(event: JobProgress | null | undefined): LoaderSnapshot {
  return event ? mergeProgress(EMPTY_SNAPSHOT, event) : EMPTY_SNAPSHOT;
}

/** 0 to 1 when the engine reports done and total, otherwise null (the scene stays alive without pretending to know). */
export function fractionOf(snapshot: Pick<LoaderSnapshot, "done" | "total">): number | null {
  if (snapshot.total === null || snapshot.total <= 0 || snapshot.done === null) return null;
  return Math.min(1, Math.max(0, snapshot.done / snapshot.total));
}

export function percentOf(snapshot: Pick<LoaderSnapshot, "done" | "total">): number | null {
  const fraction = fractionOf(snapshot);
  return fraction === null ? null : Math.round(fraction * 100);
}

export function foundCount(found: Record<string, number>, keys: readonly string[]): number {
  return keys.reduce((sum, key) => sum + Math.max(0, found[key] ?? 0), 0);
}

/** Splits `slots` among the counts in proportion, largest remainder first, so every non-zero category with room gets at least one. */
export function apportion(counts: number[], slots: number): number[] {
  const sum = counts.reduce((a, b) => a + b, 0);
  if (sum <= 0 || slots <= 0) return counts.map(() => 0);
  const exact = counts.map((c) => (c / sum) * slots);
  const base = exact.map((x) => Math.floor(x));
  const nonZero = counts.filter((c) => c > 0).length;
  if (slots >= nonZero) counts.forEach((c, i) => c > 0 && base[i] === 0 && (base[i] = 1));
  let left = slots - base.reduce((a, b) => a + b, 0);
  const order = exact.map((x, i) => ({ i, rest: x - Math.floor(x) })).sort((a, b) => b.rest - a.rest);
  for (let k = 0; left > 0 && order.length > 0; k = (k + 1) % order.length) {
    base[order[k].i] += 1;
    left -= 1;
  }
  // Rounding up the small categories can overshoot: take the extra back from the largest.
  while (left < 0) {
    const biggest = base.indexOf(Math.max(...base));
    base[biggest] -= 1;
    left += 1;
  }
  return base;
}

/**
 * The segments of the card, left to right. `null` is an empty segment. With a known fraction the card fills to that fraction; without one it
 * fills as things are found (a calm curve that never reaches full by itself).
 */
export function cardPips(snapshot: LoaderSnapshot, count = CARD_PIPS): Array<PipKind | null> {
  const counts = CARD_KINDS.map((kind) => Math.max(0, snapshot.found[kind] ?? 0));
  const sum = counts.reduce((a, b) => a + b, 0);
  const fraction = fractionOf(snapshot);
  const filled = fraction !== null ? Math.round(fraction * count) : sum > 0 ? Math.min(count - 2, Math.max(1, Math.round(count * (1 - Math.exp(-sum / 36))))) : 0;
  const pips: Array<PipKind | null> = Array.from({ length: count }, () => null);
  if (filled <= 0) return pips;
  if (sum === 0) {
    for (let i = 0; i < filled; i += 1) pips[i] = "scan";
    return pips;
  }
  let at = 0;
  apportion(counts, filled).forEach((n, i) => {
    for (let k = 0; k < n; k += 1) pips[at++] = CARD_KINDS[i];
  });
  return pips;
}

export interface LibraryTile {
  /** `null` while the tile is still waiting for its title. */
  kind: "game" | "update" | "extra" | null;
  label: string;
  /** A stable 0 to 7 so a title keeps its colour. */
  hue: number;
}

function hueOf(text: string): number {
  let hash = 0;
  for (let i = 0; i < text.length; i += 1) hash = (hash * 31 + text.charCodeAt(i)) >>> 0;
  return hash % 8;
}

/** Tiles for the library scene: one per title found (up to `count`), the rest waiting. */
export function libraryTiles(snapshot: LoaderSnapshot, count = LIBRARY_TILES): LibraryTile[] {
  const arrived = Math.max(snapshot.discovered.length, foundCount(snapshot.found, ["games"]));
  return Array.from({ length: count }, (_, i) => {
    if (i >= arrived) return { kind: null, label: "", hue: i % 8 };
    // The tiles show the newest titles: when more than `count` were found, the grid keeps the latest `count`.
    const offset = Math.max(0, snapshot.discovered.length - count);
    const item = snapshot.discovered[offset + i];
    const kind = item?.kind === "update" ? "update" : item?.kind === "extra" ? "extra" : "game";
    return { kind, label: item?.label ?? "", hue: hueOf(item?.label ?? String(i)) };
  });
}

/** `checked`: an answer is in but the engine did not say which (only a count), so the tile is shown as done without claiming an outcome. */
export type CellState = DiscoveryResult | "pending" | "checked";

export interface UpdateCounts {
  upToDate: number;
  updates: number;
  missing: number;
  checked: number;
  total: number | null;
  pending: number | null;
}

/** The three outcomes so far (from the counts when the engine sends them, otherwise from what was discovered). */
export function updateCounts(snapshot: LoaderSnapshot): UpdateCounts {
  const fromFound = foundCount(snapshot.found, UPDATE_KEYS) > 0;
  const results = snapshot.discovered.filter((d) => d.result);
  const upToDate = fromFound ? snapshot.found.upToDate ?? 0 : results.filter((d) => d.result === "current").length;
  const updates = fromFound ? snapshot.found.updates ?? 0 : results.filter((d) => d.result === "update").length;
  const missing = fromFound ? snapshot.found.missing ?? 0 : results.filter((d) => d.result === "missing").length;
  const checked = Math.max(snapshot.done ?? 0, upToDate + updates + missing);
  const total = snapshot.total;
  return { upToDate, updates, missing, checked, total, pending: total === null ? null : Math.max(0, total - checked) };
}

/** The grid of package tiles: each cell stands for one (or, with many packages, several) of them and settles when its answer is in. */
export function updateCells(snapshot: LoaderSnapshot, count = UPDATE_CELLS): CellState[] {
  const counts = updateCounts(snapshot);
  const total = Math.max(counts.total ?? 0, counts.checked, 1);
  const cells = Math.min(count, Math.max(total, 8));
  const known = snapshot.discovered.filter((d) => d.result);
  // With a result per checked item the cells follow the order the answers came in; with counts only they follow the counts.
  const useKnown = known.length >= counts.checked;
  return Array.from({ length: cells }, (_, i) => {
    const index = Math.floor((i * total) / cells);
    if (index >= counts.checked) return "pending";
    if (useKnown) return known[index]?.result ?? "checked";
    if (index < counts.upToDate) return "current";
    if (index < counts.upToDate + counts.updates) return "update";
    if (index < counts.upToDate + counts.updates + counts.missing) return "missing";
    return "checked";
  });
}

export const PIPELINE: StringKey[] = ["loader.stage.plan", "loader.stage.prepare", "loader.stage.apply", "loader.stage.check"];
const PIPELINE_NAMES = ["plan", "build", "apply", "verify"];

export interface StageItem {
  label: string;
  state: "done" | "doing" | "todo";
}

/** The steps of a staged job and where it is. Explicit `labels` win; otherwise the numbered steps seen so far, else plan, prepare, apply, check. */
export function stageItems(snapshot: LoaderSnapshot, labels?: string[]): StageItem[] {
  const numbered = /^step-(\d+)$/.exec(snapshot.stage);
  const named = PIPELINE_NAMES.indexOf(snapshot.stage);
  let items: string[];
  let active: number;
  if (labels && labels.length > 0) {
    items = labels;
    const byMessage = labels.indexOf(snapshot.message);
    active = byMessage >= 0 ? byMessage : numbered ? Number(numbered[1]) : fractionIndex(snapshot, labels.length);
  } else if (numbered && snapshot.total && snapshot.total >= 2 && snapshot.total <= 8) {
    items = Array.from({ length: snapshot.total }, (_, i) => snapshot.steps[i] ?? t("progress.step", { done: i + 1, total: snapshot.total ?? 0 }));
    active = Number(numbered[1]);
  } else {
    items = PIPELINE.map((key) => t(key));
    active = named >= 0 ? named : fractionIndex(snapshot, items.length);
  }
  active = Math.min(items.length - 1, Math.max(0, active));
  const finished = snapshot.stage === "done";
  return items.map((label, i) => ({ label, state: finished || i < active ? "done" : i === active ? "doing" : "todo" }));
}

function fractionIndex(snapshot: LoaderSnapshot, count: number): number {
  const fraction = fractionOf(snapshot);
  return fraction === null ? 0 : Math.min(count - 1, Math.floor(fraction * count));
}

/** The one visible number next to the title: "21 of 28" when known, "47 found" when only discoveries are known, otherwise nothing. */
export function counterText(snapshot: LoaderSnapshot, scene: LoaderScene): string {
  if (snapshot.done !== null && snapshot.total !== null && snapshot.total > 0) return t("loader.countOf", { done: Math.min(snapshot.done, snapshot.total), total: snapshot.total });
  const keys = scene === "card" ? CARD_KINDS : scene === "library" ? LIBRARY_KEYS : scene === "updates" ? UPDATE_KEYS : [];
  const count = foundCount(snapshot.found, keys);
  return count > 0 ? t("loader.found", { count }) : snapshot.done ? t("loader.readSoFar", { count: snapshot.done }) : "";
}

/** The sentence for the screen-reader live region: what is happening, how far, what was found. */
export function announcement(snapshot: LoaderSnapshot, scene: LoaderScene): string {
  const parts = [snapshot.message || t("common.loading")];
  const percent = percentOf(snapshot);
  const counter = counterText(snapshot, scene);
  if (percent !== null) parts.push(counter ? `${counter}, ${t("a11y.progress", { percent })}` : t("a11y.progress", { percent }));
  else if (counter) parts.push(counter);
  return parts.join(". ");
}

/** The text of the live region, changed at most once per `ms` (the newest text always arrives, just not on every tick). */
export function useThrottledText(text: string, ms = 4000): string {
  const [shown, setShown] = useState(text);
  const last = useRef(Date.now());
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const latest = useRef(text);
  latest.current = text;
  useEffect(() => {
    if (text === shown) return;
    const wait = ms - (Date.now() - last.current);
    if (wait <= 0) {
      last.current = Date.now();
      setShown(text);
      return;
    }
    if (timer.current === null) {
      timer.current = setTimeout(() => {
        timer.current = null;
        last.current = Date.now();
        setShown(latest.current);
      }, wait);
    }
  }, [text, shown, ms]);
  useEffect(
    () => () => {
      if (timer.current !== null) clearTimeout(timer.current);
    },
    [],
  );
  return shown;
}

// ---- the environment: reduced motion, window hidden, and the gallery's own switch ----------------------------------------------------

/** The gallery can force the still look; everywhere else this stays "auto" and the person's system setting decides. */
export const MotionContext = createContext<"auto" | "still">("auto");

export function prefersReducedMotion(): boolean {
  return typeof window !== "undefined" && typeof window.matchMedia === "function" && window.matchMedia("(prefers-reduced-motion: reduce)").matches;
}

/** `data-motion` and `data-paused` for the root of any loader: the stylesheet animates only when motion is "alive" and the window is visible. */
export function useLoaderAttrs(): { "data-motion": "alive" | "still"; "data-paused": "true" | undefined } {
  const forced = useContext(MotionContext);
  const [reduced, setReduced] = useState(prefersReducedMotion);
  const [hidden, setHidden] = useState(() => typeof document !== "undefined" && document.hidden);
  useEffect(() => {
    const query = typeof window !== "undefined" && typeof window.matchMedia === "function" ? window.matchMedia("(prefers-reduced-motion: reduce)") : null;
    const onMotion = () => setReduced(query?.matches === true);
    query?.addEventListener?.("change", onMotion);
    const onVisibility = () => setHidden(document.hidden);
    document.addEventListener("visibilitychange", onVisibility);
    return () => {
      query?.removeEventListener?.("change", onMotion);
      document.removeEventListener("visibilitychange", onVisibility);
    };
  }, []);
  return { "data-motion": forced === "still" || reduced ? "still" : "alive", "data-paused": hidden ? "true" : undefined };
}

// ---- feeding a loader ---------------------------------------------------------------------------------------------------------------------

/** Which of the engine's events belong to a loader listening to `topic`: its own (`topic:...`) and engine stages without a topic. */
export function eventBelongs(event: JobProgress, topic: string | undefined): boolean {
  if (!topic) return !event.stage.includes(":");
  return event.stage.startsWith(`${topic}:`) || !event.stage.includes(":");
}

/** The snapshot of a read that reports through the engine's progress channel (stays empty, so the scene stays alive, when the engine says nothing). */
export function useProgressFeed(active: boolean, topic?: string): LoaderSnapshot {
  const api = useGamesApi();
  const [snapshot, setSnapshot] = useState<LoaderSnapshot>(EMPTY_SNAPSHOT);
  useEffect(() => {
    if (!active) {
      setSnapshot(EMPTY_SNAPSHOT);
      return;
    }
    return api.subscribeProgress?.((event) => {
      if (eventBelongs(event, topic)) setSnapshot((current) => mergeProgress(current, event));
    });
  }, [api, active, topic]);
  return snapshot;
}

/** A snapshot that follows a `JobProgress` value kept by a screen (a job or a scan), accumulating discoveries across events. */
export function useSnapshotOf(progress: JobProgress | null): LoaderSnapshot {
  const [snapshot, setSnapshot] = useState<LoaderSnapshot>(EMPTY_SNAPSHOT);
  useEffect(() => {
    if (progress === null) setSnapshot(EMPTY_SNAPSHOT);
    else setSnapshot((current) => mergeProgress(current, progress));
  }, [progress]);
  return snapshot;
}

// ---- the slim status strip: words, real counts, and an honest sense of time ----------------------------------------------------------------

/** The counts a strip may show, in the order they are said, with the words they use. Zero is never shown: a number appears with its first real value. */
export const STRIP_COUNTS = ["games", "archived", "upToDate", "updates", "missing", "extras", "cards", "apps"] as const;
export type StripCount = (typeof STRIP_COUNTS)[number];

/** Which counts the engine has really supplied (greater than zero), in saying order. */
export function realCounts(found: Record<string, number>): Array<{ key: StripCount; count: number }> {
  return STRIP_COUNTS.filter((key) => (found[key] ?? 0) > 0).map((key) => ({ key, count: found[key] }));
}

/** True when the engine has said anything with a number in it (a count, a discovery or done-of-total): scenes that draw numbers wait for it. */
export function hasRealNumbers(snapshot: LoaderSnapshot): boolean {
  return Object.values(snapshot.found).some((n) => n > 0) || snapshot.discovered.length > 0 || (snapshot.total !== null && snapshot.done !== null);
}

/** Seconds since `active` became true (ticks once a second, and not at all while inactive or hidden), so a long wait can say it is still alive. */
export function useElapsed(active: boolean): number {
  const [seconds, setSeconds] = useState(0);
  useEffect(() => {
    if (!active) {
      setSeconds(0);
      return;
    }
    const started = Date.now();
    const timer = window.setInterval(() => {
      if (!document.hidden) setSeconds(Math.floor((Date.now() - started) / 1000));
    }, 1000);
    return () => window.clearInterval(timer);
  }, [active]);
  return seconds;
}

// ---- the shelf and the package tiles: what the library and update scenes draw ---------------------------------------------------------------

export const SHELF_BOOKS = 14;
export const PACKAGE_TILES = 8;

export interface ShelfBook {
  id: string;
  /** `game`, `update` or `extra`: a mark at the foot of the spine. */
  kind: "game" | "update" | "extra";
  /** A stable 0 to 7 (the spine's colour) and 0 to 3 (its height), so a title keeps its look. */
  hue: number;
  tall: number;
  /** The game's own cover, when the engine sent one; otherwise a neutral spine (never initials). */
  cover?: string;
  label: string;
}

/** The newest titles found, as books on a shelf: each arrives once (keyed by id), the oldest make room. Empty until a title is found. */
export function shelfBooks(snapshot: LoaderSnapshot, max = SHELF_BOOKS): ShelfBook[] {
  return snapshot.discovered.slice(-max).map((item) => ({
    id: item.id,
    kind: item.kind === "update" ? "update" : item.kind === "extra" ? "extra" : "game",
    hue: hueOf(item.label),
    tall: hueOf(`${item.label}!`) % 4,
    cover: typeof item.data?.cover === "string" ? item.data.cover : undefined,
    label: item.label,
  }));
}

export interface PackageTile {
  id: string;
  label: string;
  state: DiscoveryResult;
}

/** The newest packages that have an answer, by name, so each tile says which package it is. */
export function packageTiles(snapshot: LoaderSnapshot, max = PACKAGE_TILES): PackageTile[] {
  return snapshot.discovered
    .filter((d): d is Discovery & { result: DiscoveryResult } => d.result !== undefined)
    .slice(-max)
    .map((d) => ({ id: d.id, label: d.label, state: d.result }));
}
