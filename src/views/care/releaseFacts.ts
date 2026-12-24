// ./src/views/care/releaseFacts.ts
/**
 * The online facts of an app, in plain words: the newest version, the day it came out and where the answer comes from ("Newest 1.0.6 · 26 Jan 2026 · GitHub"), and for
 * an app that is up to date, the quiet "Released 6 Nov 2024 · Homebrew App Store". The engine gives `latest = { version, from, updated }`; `updated` is a date ("2024-11-06")
 * or an RFC 3339 time. Dates are written through Intl and the strings through `t()`, never as raw ISO text, and a part that is not known is left out, never guessed.
 */
import { t } from "../../i18n";
import type { CareApp } from "../../api/careTypes";

/** "26 Jan 2026" for a date or a time the engine gave (a day is read as that day, whatever the time zone of the computer); null when it cannot be read. */
export function releaseDate(updated: string | null | undefined): string | null {
  const text = (updated ?? "").trim();
  if (text === "") return null;
  const day = /^(\d{4})-(\d{2})-(\d{2})$/.exec(text);
  const when = day ? new Date(Date.UTC(Number(day[1]), Number(day[2]) - 1, Number(day[3]))) : new Date(text);
  if (Number.isNaN(when.getTime())) return null;
  return new Intl.DateTimeFormat("en-GB", { day: "numeric", month: "short", year: "numeric", timeZone: day ? "UTC" : undefined }).format(when).replace(/\bSept\b/, "Sep");
}

/** Where the newest version was found, in words ("GitHub", "Homebrew App Store"). */
export function sourceWord(from: "appstore" | "github"): string {
  return t(from === "github" ? "homebrew.facts.from.github" : "homebrew.facts.from.appstore");
}

/** "Newest 1.0.6 · 26 Jan 2026 · GitHub": for an app with a newer version, one whose version is unclear, or one that is not on the card. Null when no newest version is known. */
export function newestFacts(app: CareApp): string | null {
  const latest = app.latest;
  if (!latest) return null;
  return [t("homebrew.facts.newest", { version: latest.version }), releaseDate(latest.updated), sourceWord(latest.from)].filter(Boolean).join(" · ");
}

/** "Released 6 Nov 2024 · Homebrew App Store": the quiet line of an app that is up to date, only when the day is known. */
export function releasedFacts(app: CareApp): string | null {
  const latest = app.latest;
  const date = releaseDate(latest?.updated);
  if (!latest || !date) return null;
  return [t("homebrew.facts.released", { date }), sourceWord(latest.from)].join(" · ");
}

/** The start-up files come from their own GitHub release pages and carry no date from the engine: "Newest 1.12.2 · GitHub". */
export function startUpNewest(version: string | null): string | null {
  return version ? [t("homebrew.facts.newest", { version }), sourceWord("github")].join(" · ") : null;
}
