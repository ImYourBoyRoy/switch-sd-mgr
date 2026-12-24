// ./src/views/games/NamesDbPanel.tsx
/**
 * The Game names database as a feature of its own: a compact panel on My SD (what it is in one sentence, how big and how fresh, one button, and two
 * switches) and a one-line status in Games. The database is a public list of game names and pictures, downloaded as one file; the card's own names and
 * pictures always win and the list only fills in what the card could not give. "Keep it up to date" is on by default; fetching pictures is off.
 */
import { BookText } from "lucide-react";
import { t } from "../../i18n";
import type { NamesDb, NamesDbResult } from "../../api/types";
import { Button, StatusPill } from "../../components/kit";
import { useGames } from "./GamesContext";

/** "today", "yesterday" or "3 days ago", from whole days. */
export function daysWords(days: number | undefined): string {
  if (days === undefined || days <= 0) return t("namesdb.when.today");
  if (days === 1) return t("namesdb.when.yesterday");
  return t("namesdb.when.days", { days });
}

/** "2 Dec 2026". */
export function dayOf(iso: string | undefined): string | null {
  if (!iso) return null;
  const when = new Date(iso);
  return Number.isNaN(when.getTime()) ? null : when.toLocaleDateString(undefined, { day: "numeric", month: "short", year: "numeric" });
}

/** The one line about what is on this computer. */
export function namesLine(status: NamesDb): string {
  if (status.state !== "ready") return t("namesdb.line.none", { mb: status.downloadMegabytes });
  const got = dayOf(status.updatedAt);
  return got ? t("namesdb.line.ready", { count: status.entries.toLocaleString(), date: got, when: daysWords(status.ageDays) }) : t("namesdb.line.ready.nodate", { count: status.entries.toLocaleString(), when: daysWords(status.ageDays) });
}

/** What a look at the list did, in a sentence (nothing for the quiet answers of the automatic look). */
export function resultLine(result: NamesDbResult | null, status: NamesDb | null): string | null {
  switch (result) {
    case "downloaded":
      return t("namesdb.result.downloaded", { count: (status?.entries ?? 0).toLocaleString() });
    case "updated":
      return t("namesdb.result.updated", { count: (status?.entries ?? 0).toLocaleString() });
    case "up_to_date":
      return t("namesdb.result.up_to_date");
    case "offline":
      return status?.state === "ready" ? t("namesdb.result.offline") : t("namesdb.result.offline.none");
    default:
      return null;
  }
}

export function NamesDbPanel() {
  const { namesDb, namesDbBusy, namesDbResult, updateNamesDb, changeNamesDb } = useGames();
  if (!namesDb) return null;
  const ready = namesDb.state === "ready";
  const result = resultLine(namesDbResult, namesDb);
  return (
    <section className="names-db" aria-labelledby="names-db-title">
      <header className="names-db-head">
        <span className="tile-icon" aria-hidden="true">
          <BookText size={20} strokeWidth={2} />
        </span>
        <h3 id="names-db-title">{t("namesdb.title")}</h3>
        <span className="stat-status">
          <StatusPill tone={ready ? "good" : "neutral"}>{ready ? t("namesdb.pill.ready") : t("namesdb.pill.none")}</StatusPill>
        </span>
      </header>
      <p className="names-db-what">{t("namesdb.what")}</p>
      <p className="names-db-line num">{namesLine(namesDb)}</p>
      <div className="names-db-action">
        <Button variant={ready ? "secondary" : "primary"} onClick={() => void updateNamesDb()} disabled={namesDbBusy}>
          {namesDbBusy ? t("namesdb.action.busy") : ready ? t("namesdb.action.update") : t("namesdb.action.get")}
        </Button>
        <span className="names-db-result" role="status" aria-live="polite">
          {result}
        </span>
      </div>
      <div className="names-db-switches">
        <label className="switch-row">
          <input type="checkbox" checked={namesDb.keepUpToDate} onChange={(event) => void changeNamesDb({ keepUpToDate: event.target.checked })} />
          <span>{t("namesdb.keep")}</span>
        </label>
        <p className="drawer-note">{t("namesdb.keep.hint")}</p>
        <label className="switch-row">
          <input type="checkbox" checked={namesDb.fetchPictures} onChange={(event) => void changeNamesDb({ fetchPictures: event.target.checked })} />
          <span>{t("namesdb.pictures")}</span>
        </label>
        <p className="drawer-note">{t("namesdb.pictures.hint")}</p>
      </div>
    </section>
  );
}

/** The one line in Games: how the list stands, and the way to update it. */
export function NamesDbLine({ unnamed = 0 }: { unnamed?: number }) {
  const { namesDb, namesDbBusy, namesDbResult, updateNamesDb } = useGames();
  if (!namesDb) return null;
  const ready = namesDb.state === "ready";
  const result = resultLine(namesDbResult, namesDb);
  return (
    <p className="names-line">
      <BookText size={15} aria-hidden="true" />
      <span>
        {ready ? t("namesdb.games.line", { count: namesDb.entries.toLocaleString(), when: daysWords(namesDb.ageDays) }) : unnamed > 0 ? t("namesdb.games.none.unnamed") : t("namesdb.games.none")}
        {result ? <span className="names-line-result" role="status"> {result}</span> : null}
      </span>
      <button type="button" className="btn-ghost" onClick={() => void updateNamesDb()} disabled={namesDbBusy} aria-label={namesDbBusy ? t("namesdb.action.busy") : ready ? t("namesdb.games.update.aria") : t("namesdb.action.get")}>
        {namesDbBusy ? t("namesdb.action.busy") : ready ? t("namesdb.games.update") : t("namesdb.action.get")}
      </button>
    </p>
  );
}
