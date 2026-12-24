// ./src/views/games/gamesCheckModel.ts
/**
 * "Check my games": the plain logic behind the check screens, with no React in it (so it is tested on its own). How big the check is and how long it takes
 * (about one minute for every 5 GB, from the sizes the games list already holds), how the engine's answer is grouped (the games that need a look first), the
 * words for the summary, a game's status and a file that does not match, and the small summary the app remembers per card so My SD, Games and Card health can say
 * "Games checked 3 days ago: all good" without asking the card again.
 */
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import { formatBytes, relativeTime } from "../../api/format";
import type { Game, GameCheckGame, GameCheckProblem, GameCheckStatus, GamesCheck, JobProgress } from "../../api/types";
import type { Mood, PillTone } from "../../components/kit";

/** The engine reads about this much in a minute (the owner's measure on a real card: 5 GB a minute). */
export const BYTES_PER_MINUTE = 5_000_000_000;

export interface CheckEstimate {
  games: number;
  /** Bytes of the games' files; 0 when no game's size is known. */
  bytes: number;
  /** Whole minutes, at least one; null when the size is not known. */
  minutes: number | null;
}

/** The games a check would read: installed ones (an archived game has no files), narrowed to `only` when given. */
export function estimateCheck(games: readonly Game[], only?: readonly string[]): CheckEstimate {
  const scope = games.filter((g) => !g.archived && !g.partial && (!only || only.length === 0 || only.includes(g.id)));
  const bytes = scope.reduce((sum, g) => sum + Math.max(0, g.sizeBytes), 0);
  return { games: scope.length, bytes, minutes: bytes > 0 ? Math.max(1, Math.ceil(bytes / BYTES_PER_MINUTE)) : null };
}

/** The two plain sentences about how big the check is: "15 games, about 62 GB." and "It takes about 13 minutes." (or "a few minutes" when no size is known). */
export function sizeSentences(estimate: CheckEstimate): string[] {
  const lines: string[] = [];
  if (estimate.games > 0 && estimate.bytes > 0) lines.push(t("gcheck.before.size", { count: estimate.games, size: formatBytes(estimate.bytes) }));
  else if (estimate.games > 0) lines.push(t("gcheck.before.count", { count: estimate.games }));
  lines.push(estimate.minutes === null ? t("gcheck.before.time.unknown") : t("gcheck.before.time", { count: estimate.minutes }));
  return lines;
}

export interface CheckGroups {
  /** Games that need a look, the most worrying first (damaged, then missing files, then unreadable). */
  attention: GameCheckGame[];
  good: GameCheckGame[];
  archived: GameCheckGame[];
  /** Games the check could not look at (the engine's `not_checked`). */
  notChecked: GameCheckGame[];
}

const ATTENTION_ORDER: GameCheckStatus[] = ["damaged", "incomplete", "unreadable"];

export function groupChecked(check: GamesCheck): CheckGroups {
  const by = (status: GameCheckStatus) => check.games.filter((g) => g.status === status);
  const attention = ATTENTION_ORDER.flatMap(by);
  return { attention, good: by("good"), archived: by("archived"), notChecked: by("not_checked") };
}

export interface CheckSummary {
  mood: Mood;
  title: string;
  body: string;
}

/** The summary panel's words: what the check found in one sentence, and what it means. */
export function summaryOf(check: GamesCheck, groups: CheckGroups = groupChecked(check)): CheckSummary {
  const bad = groups.attention.length;
  if (bad === 0) {
    if (check.overall === "not_checked" || groups.good.length === 0) return { mood: "attention", title: check.headline || t("gcheck.result.title.notChecked"), body: t("gcheck.result.notChecked.body") };
    const only = check.scope === "some" && groups.good.length === 1 ? groups.good[0] : null;
    return { mood: "current", title: only ? t("gcheck.result.title.game.good", { name: nameOf(only) }) : t("gcheck.result.title.good", { count: groups.good.length }), body: t("gcheck.result.good.body") };
  }
  const kinds = new Set(groups.attention.map((g) => g.status));
  const key: StringKey = kinds.size > 1 ? "gcheck.result.title.mixed" : kinds.has("damaged") ? "gcheck.result.title.damaged" : kinds.has("incomplete") ? "gcheck.result.title.incomplete" : "gcheck.result.title.unreadable";
  const first = t(key, { count: bad });
  return {
    mood: kinds.has("incomplete") && kinds.size === 1 ? "attention" : "danger",
    title: groups.good.length > 0 ? `${first} ${t("gcheck.result.othersFine")}` : first,
    body: t("gcheck.result.problem.body"),
  };
}

/** A game's name, or the stand-in the Games list uses when none is known. */
export function nameOf(game: Pick<GameCheckGame, "name" | "applicationId">): string {
  return game.name && game.name.trim() !== "" ? game.name : t("games.archived.name", { id: `…${game.applicationId.slice(-4)}` });
}

export const PILL: Record<GameCheckStatus, { tone: PillTone; label: StringKey }> = {
  good: { tone: "good", label: "gcheck.pill.good" },
  damaged: { tone: "danger", label: "gcheck.pill.damaged" },
  incomplete: { tone: "warn", label: "gcheck.pill.incomplete" },
  unreadable: { tone: "warn", label: "gcheck.pill.unreadable" },
  archived: { tone: "neutral", label: "gcheck.pill.archived" },
  not_checked: { tone: "neutral", label: "gcheck.pill.not_checked" },
};

/** One file that did not match, in a quiet line: "An extra (…b003) does not match what it should be, 120 MB". Never an id in full, never a technical word. */
export function problemLine(problem: GameCheckProblem): string {
  const what = t(`gcheck.what.${problem.what}` as StringKey);
  const kind = t(`gcheck.kind.${problem.kind}` as StringKey);
  const tail = problem.contentId.length >= 4 ? ` (…${problem.contentId.slice(-4)})` : "";
  const size = problem.bytes !== null && problem.bytes > 0 ? `, ${formatBytes(problem.bytes)}` : "";
  return `${kind}${tail} ${what}${size}`;
}

/** What a game that needs a look says in its three parts: the engine's own words, or the app's sentence when the engine said nothing. */
export function threeParts(game: GameCheckGame): { what: string; safe: string; next: string } {
  const key = game.status === "damaged" ? "damaged" : game.status === "incomplete" ? "incomplete" : "unreadable";
  const name = nameOf(game);
  return {
    what: game.whatHappened ?? t(`gcheck.fallback.${key}.what` as StringKey, { name }),
    safe: game.stillSafe ?? t("gcheck.fallback.safe"),
    next: game.whatToDo ?? t(`gcheck.fallback.${key}.next` as StringKey),
  };
}

// ---- what the app remembers per card -----------------------------------------------------------------------------------------------

/** The small summary kept for a card (a few lines of storage, never the whole result). */
export interface RememberedCheck {
  checkedAt: string;
  overall: GamesCheck["overall"];
  totals: GamesCheck["totals"];
  problemGames: Array<{ applicationId: string; name: string | null; status: GameCheckStatus }>;
}

export type RememberedChecks = Record<string, RememberedCheck>;

export const REMEMBER_KEY = "gamesCheck";

/** The card's name as the key (the same card is the same card whether it is asked by its label or by `card:LABEL`). */
export const cardKeyOf = (card: string): string => card.replace(/^card:/, "").trim().toLowerCase();

/** Only a check of the whole card is remembered: a check of one game must not say "all good" for the card. Null when nothing should be kept. */
export function rememberable(check: GamesCheck): RememberedCheck | null {
  if (check.scope !== "all" || check.overall === "not_checked") return null;
  return {
    checkedAt: check.checkedAt,
    overall: check.overall,
    totals: check.totals,
    problemGames: check.games.filter((g) => g.status === "damaged" || g.status === "incomplete" || g.status === "unreadable").map((g) => ({ applicationId: g.applicationId, name: g.name, status: g.status })),
  };
}

export function isRememberedChecks(value: unknown): value is RememberedChecks {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

/** When the check ended, in seconds (the engine writes a date and time); null when it cannot be read. */
export function checkedSeconds(checkedAt: string): number | null {
  const ms = Date.parse(checkedAt);
  return Number.isFinite(ms) ? ms / 1000 : null;
}

export interface RememberedLine {
  tone: "good" | "attention";
  text: string;
}

/** "Games checked 3 days ago: all good" or "Games checked yesterday: 2 games had damaged or missing files"; null when the card was never checked (nothing nags). */
export function rememberedLine(remembered: RememberedCheck | undefined | null, now = Date.now() / 1000): RememberedLine | null {
  if (!remembered || typeof remembered !== "object") return null;
  const seconds = checkedSeconds(remembered.checkedAt);
  const when = seconds === null ? t("gcheck.last.sometime") : relativeTime(seconds, now);
  const bad = remembered.problemGames?.length ?? 0;
  if (remembered.overall === "good" && bad === 0) return { tone: "good", text: t("gcheck.last.good", { when }) };
  if (bad > 0) return { tone: "attention", text: t("gcheck.last.problem", { when, count: bad }) };
  return null;
}

// ---- the running panel ---------------------------------------------------------------------------------------------------------------

/** How many games are finished of how many, from the engine's running counts (null until it says). */
export function gamesProgress(progress: JobProgress | null): { done: number; total: number } | null {
  const found = progress?.found;
  if (!found || typeof found.games_total !== "number" || found.games_total <= 0) return null;
  return { done: Math.min(Math.max(0, found.games_done ?? 0), found.games_total), total: found.games_total };
}
