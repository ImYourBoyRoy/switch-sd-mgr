// ./src/views/games/GamesCheckResult.tsx
/**
 * The result of "Check my games": one summary panel (all good, or how many games need a look), the games that need a look first (each in the usual three plain
 * parts, the files that did not match listed quietly, and the two ways forward that already exist: add the game again, remove the game), then ONE calm collapsed list
 * of the games that are good and a quiet note for archived games. Nothing here acts: both buttons only open the screens that review and then act.
 */
import { Info, PackagePlus, ShieldCheck, Trash2 } from "lucide-react";
import { t } from "../../i18n";
import { formatBytes } from "../../api/format";
import type { GameCheckGame, GamesCheck } from "../../api/types";
import { Button, Disclosure, GameArt, ListSection, StatusPill, SummaryPanel, ThreePart } from "../../components/kit";
import { PILL, groupChecked, nameOf, problemLine, summaryOf, threeParts } from "./gamesCheckModel";

export interface CheckActions {
  /** Whether the card may be changed; without it the buttons are not offered and one calm sentence says why. */
  canChange: boolean;
  onAddAgain?: (applicationId: string) => void;
  onRemove?: (applicationId: string) => void;
}

function AttentionCard({ game, art, actions }: { game: GameCheckGame; art?: string; actions: CheckActions }) {
  const pill = PILL[game.status];
  const parts = threeParts(game);
  const name = nameOf(game);
  const tone = game.status === "damaged" ? "danger" : "warn";
  return (
    <li className="finding-card gcheck-game" data-tone={tone} data-status={game.status}>
      <header className="finding-card-head">
        <GameArt url={art} name={name} size="sm" />
        <h3>
          {name}
          {game.version ? <span className="gcheck-version num">{t("games.version", { version: game.version })}</span> : null}
        </h3>
        <StatusPill tone={pill.tone}>{t(pill.label)}</StatusPill>
      </header>
      <ThreePart tone={tone} what={parts.what} safe={parts.safe} next={parts.next} />
      {game.problems.length > 0 ? (
        <Disclosure label={t("gcheck.files.show", { count: game.problems.length })}>
          <ul className="gcheck-files">
            {game.problems.map((p) => (
              <li key={`${p.contentId}:${p.what}`}>{problemLine(p)}</li>
            ))}
          </ul>
          <p className="care-quiet">{t("gcheck.files.of", { checked: game.filesChecked, count: game.filesTotal, size: formatBytes(game.bytesChecked) })}</p>
        </Disclosure>
      ) : null}
      {actions.canChange && (actions.onAddAgain || actions.onRemove) ? (
        <>
          <div className="finding-actions" role="group" aria-label={t("gcheck.actions.for", { name })}>
            {actions.onAddAgain ? (
              <Button icon={<PackagePlus size={16} aria-hidden="true" />} onClick={() => actions.onAddAgain?.(game.applicationId)}>
                {t("gcheck.action.add")}
              </Button>
            ) : null}
            {actions.onRemove ? (
              <Button variant="danger" icon={<Trash2 size={16} aria-hidden="true" />} onClick={() => actions.onRemove?.(game.applicationId)}>
                {t("gcheck.action.remove")}
              </Button>
            ) : null}
          </div>
          <p className="care-quiet">{t("gcheck.action.note")}</p>
        </>
      ) : null}
    </li>
  );
}

export function GamesCheckResult({ check, icons, actions }: { check: GamesCheck; icons: ReadonlyMap<string, string | undefined>; actions: CheckActions }) {
  const groups = groupChecked(check);
  const summary = summaryOf(check, groups);
  return (
    <>
      <SummaryPanel id="gcheck-summary-title" compact mood={summary.mood} icon={summary.mood === "current" ? ShieldCheck : undefined} title={summary.title}>
        <p>{summary.body}</p>
      </SummaryPanel>
      {groups.attention.length > 0 ? (
        <ListSection title={t("gcheck.section.attention")} count={groups.attention.length} note={!actions.canChange ? t("gcheck.lookOnly") : undefined}>
          <ul className="finding-cards">
            {groups.attention.map((g) => (
              <AttentionCard key={g.applicationId} game={g} art={icons.get(g.applicationId)} actions={actions} />
            ))}
          </ul>
        </ListSection>
      ) : null}
      {groups.notChecked.length > 0 ? <p className="care-quiet">{t("gcheck.notChecked.games", { count: groups.notChecked.length, names: groups.notChecked.map(nameOf).join(", ") })}</p> : null}
      {check.unchecked.length > 0 ? (
        <ListSection title={t("health.section.unchecked")} count={check.unchecked.length} note={t("health.notChecked.sub")}>
          <ul className="finding-cards">
            {check.unchecked.map((u) => (
              <li className="finding-card" key={u.id} data-tone="accent">
                <header className="finding-card-head">
                  <span className="icon-tile" data-tone="accent" aria-hidden="true">
                    <Info size={20} strokeWidth={2} />
                  </span>
                  <h3>{u.title}</h3>
                </header>
                <ThreePart tone="accent" what={u.whatHappened} safe={u.stillSafe} next={u.whatToDo} />
              </li>
            ))}
          </ul>
        </ListSection>
      ) : null}
      {groups.good.length > 0 ? (
        <Disclosure label={t("gcheck.section.good", { count: groups.good.length })}>
          <ul className="gcheck-good">
            {groups.good.map((g) => (
              <li key={g.applicationId}>
                <span>{nameOf(g)}</span>
                <span className="num">{formatBytes(g.bytesChecked)}</span>
              </li>
            ))}
          </ul>
        </Disclosure>
      ) : null}
      {groups.archived.length > 0 ? <p className="care-quiet">{t("gcheck.archived.note", { count: groups.archived.length })}</p> : null}
    </>
  );
}
