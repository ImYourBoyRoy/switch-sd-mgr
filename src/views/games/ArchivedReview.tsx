// ./src/views/games/ArchivedReview.tsx
/**
 * The archived games, reviewed: a list (not pictures) where every row says what the console remembers, where its entry lives and what the game folders (which can be network
 * shares) hold of it, so the person can bring games back in place or clear their leftover entries, one by one or many at once. It never changes anything by itself: the two
 * actions open the install review and the removal review the screen already has. Nothing is asked of the engine per game: `useArchivedMatch` asks once for all of them.
 */
import { useMemo, useState } from "react";
import { FolderOpen, FolderSearch } from "lucide-react";
import { t } from "../../i18n";
import type { Game } from "../../api/types";
import { Button, LiveLoader, useSnapshotOf } from "../../components/kit";
import { ArchivedRow } from "./ArchivedRow";
import { blank, splitInstallable } from "./archivedModel";
import type { ArchivedMatches } from "./useArchivedMatch";

/** The rows drawn at first; "Show more" adds the next ones, so hundreds of archived games stay quick. */
const PAGE = 50;

export function ArchivedReview({ games, total, writable, found, onOpen, onInstall, onRemove, onOpenFolders }: { games: Game[]; /** Every archived game of the card (the list may be searched). */ total: Game[]; writable: boolean; found: ArchivedMatches; onOpen: (game: Game) => void; /** Opens the install review for these games (the ones the folders can bring back). */ onInstall: (games: Game[]) => void; onRemove: (games: Game[]) => void; onOpenFolders?: () => void }) {
  const [selected, setSelected] = useState<ReadonlySet<string>>(new Set());
  const [shown, setShown] = useState(PAGE);
  const snapshot = useSnapshotOf(found.progress);
  const chosen = useMemo(() => games.filter((g) => selected.has(g.id)), [games, selected]);
  const { ready, left } = splitInstallable(chosen, found.matches);
  const allChosen = games.length > 0 && chosen.length === games.length;
  const toggle = (game: Game) =>
    setSelected((current) => {
      const next = new Set(current);
      if (next.has(game.id)) next.delete(game.id);
      else next.add(game.id);
      return next;
    });
  const kinds = new Set([...found.matches.values()].map((m) => m.kind));
  const bringBack = splitInstallable(total, found.matches).ready.length;
  // Nothing is counted while the folders cannot answer yet (not looked through, none chosen): the rows say so, and "0 of 8 can be brought back" would be untrue.
  const unanswered = [...found.matches.values()].every((m) => m.kind === "not_scanned" || m.kind === "no_folders");
  const summary =
    found.state === "error"
      ? t("archived.status.unknown")
      : found.state !== "ready"
        ? t("archived.summary.checking")
        : unanswered && total.length > 0
          ? null
          : total.length === 1
          ? t(bringBack === 1 ? "archived.summary.one.yes" : "archived.summary.one.no")
          : t("archived.summary", { count: total.length, ready: bringBack });
  return (
    <section className="archived-review" aria-label={t("archived.review.label")}>
      <div className="archived-intro">
        <p>{t("games.archived.intro")}</p>
        {summary ? (
          <p className="archived-summary" aria-live="polite">
            {summary}
          </p>
        ) : null}
        <div className="archived-intro-actions">
          {found.state === "error" ? <Button onClick={found.reload}>{t("common.tryAgain")}</Button> : null}
          {kinds.has("not_scanned") && !found.scanning ? (
            <Button icon={<FolderSearch size={16} aria-hidden="true" />} onClick={found.look}>
              {t("archived.action.look")}
            </Button>
          ) : null}
          {(kinds.has("no_folders") || kinds.has("unreachable")) && onOpenFolders ? (
            <Button icon={<FolderOpen size={16} aria-hidden="true" />} onClick={onOpenFolders}>
              {t(kinds.has("no_folders") ? "reinstall.blocked.action.choose" : "reinstall.blocked.action.open")}
            </Button>
          ) : null}
        </div>
      </div>
      {found.scanning ? (
        <LiveLoader
          scene="library"
          size="sm"
          snapshot={snapshot.message ? snapshot : { ...snapshot, message: t("library.scan.starting") }}
          title={t("loader.title.library")}
          note={`${t("progress.canUse")} ${t("progress.cancelSafe")}`}
          actions={
            <button type="button" className="btn-secondary" onClick={found.stop}>
              {t("progress.cancel")}
            </button>
          }
        />
      ) : null}
      {writable && games.length > 0 ? (
        <div className="select-bar archived-bar" role="group" aria-label={t("archived.bar.label")}>
          <label className="switch-row">
            <input type="checkbox" checked={allChosen} onChange={() => setSelected(allChosen ? new Set() : new Set(games.map((g) => g.id)))} /> {t("select.all")}
          </label>
          <span className="select-count" aria-live="polite">
            {t("select.count", { count: chosen.length })}
          </span>
          <span className="toolbar-end">
            <Button disabled={ready.length === 0} onClick={() => onInstall(ready)}>
              {ready.length === 0 ? t("archived.bar.install.none") : t("archived.bar.install", { count: ready.length })}
            </Button>
            <button type="button" className="btn-danger" disabled={chosen.length === 0} onClick={() => onRemove(chosen)}>
              {chosen.length === 0 ? t("archived.bar.remove.none") : t("archived.bar.remove", { count: chosen.length })}
            </button>
          </span>
        </div>
      ) : null}
      {writable && left > 0 ? (
        <p className="drawer-note" role="status">
          {t("archived.bar.skip", { count: left })}
        </p>
      ) : null}
      <ul className="archived-list" role="list" aria-label={t("games.listLabel")}>
        {games.slice(0, shown).map((game) => (
          <ArchivedRow
            key={game.id}
            game={game}
            match={found.matches.get(game.id) ?? blank("checking")}
            writable={writable}
            selected={selected.has(game.id)}
            onToggle={toggle}
            onOpen={onOpen}
            onInstall={(g) => onInstall([g])}
            onRemove={(g) => onRemove([g])}
          />
        ))}
      </ul>
      {games.length > shown ? (
        <div className="archived-more">
          <Button onClick={() => setShown(shown + PAGE)}>{t("archived.more", { count: games.length - shown })}</Button>
        </div>
      ) : null}
    </section>
  );
}
