/**
 * Card health: one summary panel, three numbers (what passed, what is worth a look, what is wrong), then every finding as a card in three plain parts
 * (what happened, what is still safe, what to do), written by the engine and shown as written. A fix button (named for what it removes) appears only when the
 * engine can apply the fix; otherwise the finding says what to do. The checks that came out fine are one calm list at the end.
 */
import { useMemo, useState } from "react";
import type { HealthFinding } from "../../api/types";
import { CircleAlert, CircleCheck, HeartPulse, Info, RefreshCw, ShieldCheck, TriangleAlert } from "lucide-react";
import { t } from "../../i18n";
import { useGamesApi } from "../../api/gamesApi";
import type { RemoveItem, UncheckedItem } from "../../api/types";
import { requestGamesIntent } from "../../lib/gamesIntent";
import { Button, ErrorPanel, ListSection, LoadingPanel, ScreenHead, StatGrid, StatTile, StatusPill, SummaryPanel, ThreePart } from "../../components/kit";
import { FindingCard } from "./FindingCard";
import { archivedNames, canFixFinding, fixKindOf, leftWords } from "./healthFixModel";
import { useHealthFixes } from "./useHealthFixes";
import { LookOnlyNote } from "./LookOnlyNote";
import { RepairFlow } from "./RepairFlow";
import { RemoveFlow } from "./RemoveFlow";
import { GamesCheck } from "./GamesCheck";
import { rememberedLine } from "./gamesCheckModel";
import type { RememberedLine } from "./gamesCheckModel";
import { useCheckMemory } from "./useGamesCheck";
import { useCardData, useGames } from "./GamesContext";
import { splitFindings } from "./healthSplit";

export { splitFindings };

/** The code the engine gives to "whether a game file is damaged": the one check this app can run itself (Check my games) and show here. */
const GAME_FILES_CODE = "not_hashed";

/** A check that could not run: three plain parts and no alarm. Nothing is known to be wrong with it. The game-files one has a real button that runs it. */
function UncheckedCard({ item, onCheck, last }: { item: UncheckedItem; onCheck?: () => void; last?: RememberedLine | null }) {
  return (
    <li className="finding-card" data-tone="accent">
      <header className="finding-card-head">
        <span className="icon-tile" data-tone="accent" aria-hidden="true">
          <Info size={20} strokeWidth={2} />
        </span>
        <h3>{item.title}</h3>
      </header>
      <ThreePart wide tone="accent" what={item.whatHappened} safe={item.stillSafe} next={item.whatToDo} />
      {item.code === GAME_FILES_CODE && onCheck ? (
        <div className="finding-actions">
          <Button icon={<ShieldCheck size={16} aria-hidden="true" />} onClick={onCheck}>
            {t("gcheck.health.button")}
          </Button>
        </div>
      ) : null}
      {item.code === GAME_FILES_CODE && last ? <p className="gcheck-last" data-tone={last.tone}>{last.text}</p> : null}
    </li>
  );
}

export function CardHealthView({ openAdd, openGames }: { /** Opens Add games with these games chosen (the result of Check my games offers it for a damaged game). */ openAdd?: (ids: string[]) => void; /** Opens the Games screen on the card's own games (the archived-games finding goes there to be reviewed). */ openGames?: () => void } = {}) {
  const api = useGamesApi();
  const { card, cardGames } = useGames();
  const { data, loading, error, reload } = useCardData((id) => api.cardHealth(id));
  const firmware = useCardData((id) => api.firmwareStatus(id));
  const games = useCardData((id) => api.listGames(id));
  const names = useMemo(() => new Map((games.data ?? []).map((g) => [g.id, g.name])), [games.data]);
  const [repairing, setRepairing] = useState<string | null>(null);
  // Check my games (opened by the button of the check that could not run) and the removal review a result can open.
  const [checking, setChecking] = useState(false);
  const [removing, setRemoving] = useState<RemoveItem[] | null>(null);
  // The archived games' finding is a review, not a removal: it moves to the Games screen with the Archived list on (the person picks game by game there).
  const fixes = useHealthFixes({ reload, onReviewArchived: () => { requestGamesIntent("archived"); openGames?.(); } });
  const { remembered, remember } = useCheckMemory(card?.label);
  const lastCheck = rememberedLine(remembered);

  const overall = data?.overall ?? null;
  const writable = card?.writable ?? false;
  const split = data ? splitFindings(data.findings) : null;
  const toDo = split ? [...split.problems, ...split.look] : [];
  // The checks that could not run (never findings): three plain parts each; an older engine's one-line notes fall back to plain text.
  const unchecked = data?.unchecked ?? [];
  // Every empty folder has its own button now (the console storage's and the memory card's); one quiet sentence says how many no fix covers, only when some are left.
  const left = leftWords(data?.tidy);
  const canChange = writable && (cardGames?.canChange ?? true);
  const fixOffered = (f: HealthFinding) => canFixFinding(f, writable, cardGames?.canChange ?? true);
  const fixable = Boolean(data?.findings.some((f) => fixOffered(f) || (writable && (f.repairGameIds?.length ?? 0) > 0)));
  const oneFinding = (f: HealthFinding) => (
    <FindingCard key={f.id} finding={f} canFix={writable} fixable={fixOffered(f)} onFix={fixes.run} names={names} onRepair={setRepairing} note={f.code === "empty_folders" && fixKindOf(f) === "console_tidy" ? left : null} details={archivedNames(f, names)} />
  );
  return (
    <div className="view care-view health-view">
      <ScreenHead
        title={t("health.title")}
        subtitle={t("health.subtitle")}
        action={
          <Button variant={fixable ? "secondary" : "primary"} icon={<RefreshCw size={16} aria-hidden="true" />} onClick={reload}>
            {t("health.check")}
          </Button>
        }
      />
      {error ? <ErrorPanel error={error} onRetry={reload} /> : null}
      {loading && !data ? <LoadingPanel scene="card" topic="health" rows="plain" rowCount={3} /> : null}
      {data && split ? (
        <div className="care-body">
          <LookOnlyNote card={card} />
          <SummaryPanel
            id="health-summary-title"
            mood={overall === "good" ? "current" : overall === "problem" ? "danger" : "attention"}
            icon={overall === "good" || overall === "not_checked" ? HeartPulse : undefined}
            title={overall === "good" ? (unchecked.length > 0 && data.headline ? data.headline : t("health.ok.title")) : overall === "problem" ? t("health.problem.title") : overall === "not_checked" ? t("health.notchecked.title") : t("health.attention.title")}
          >
            <p>
              {overall === "good"
                ? unchecked.length > 0
                  ? t("health.ok.partial", { count: split.good.length })
                  : t("health.ok.body")
                : overall === "problem"
                  ? t("health.problem.body")
                  : overall === "not_checked"
                    ? t("health.notchecked.body")
                    : t("health.attention.body")}
            </p>
            {firmware.data?.installed ? <p>{t("health.system", { version: firmware.data.installed })}</p> : firmware.error ? <p>{t("health.system.unknown")}</p> : null}
          </SummaryPanel>
          <StatGrid columns={3}>
            <StatTile icon={CircleCheck} tone="good" title={t("health.stat.good")} value={String(split.good.length)} line={t("health.stat.good.line")} />
            <StatTile icon={CircleAlert} tone={split.look.length > 0 ? "warn" : "neutral"} title={t("health.stat.look")} value={split.look.length > 0 ? String(split.look.length) : t("health.stat.none")} line={t("health.stat.look.line")} />
            <StatTile icon={TriangleAlert} tone={split.problems.length > 0 ? "danger" : "neutral"} title={t("health.stat.problem")} value={split.problems.length > 0 ? String(split.problems.length) : t("health.stat.none")} line={t("health.stat.problem.line")} />
          </StatGrid>
          {toDo.length > 0 ? (
            <ListSection title={t("health.section.look")} count={toDo.length}>
              <ul className="finding-cards">
                {toDo.map(oneFinding)}
              </ul>
            </ListSection>
          ) : null}
          {split.good.length > 0 || lastCheck?.tone === "good" ? (
            <ListSection title={t("health.section.good")} count={split.good.length + (lastCheck?.tone === "good" ? 1 : 0)}>
              <ul className="finding-cards" data-quiet="true">
                {split.good.map(oneFinding)}
                {lastCheck?.tone === "good" ? (
                  <li className="finding-card" data-tone="good">
                    <header className="finding-card-head">
                      <span className="icon-tile" data-tone="good" aria-hidden="true">
                        <CircleCheck size={20} strokeWidth={2} />
                      </span>
                      <h3>{t("gcheck.health.good")}</h3>
                      <StatusPill tone="good">{t("health.severity.ok")}</StatusPill>
                    </header>
                    <p className="gcheck-last">{lastCheck.text}</p>
                  </li>
                ) : null}
              </ul>
            </ListSection>
          ) : null}
          {unchecked.length > 0 ? (
            <ListSection title={t("health.section.unchecked")} count={unchecked.length} note={t("health.notChecked.sub")}>
              <ul className="finding-cards">
                {unchecked.map((u) => (
                  <UncheckedCard key={u.id} item={u} onCheck={() => setChecking(true)} last={lastCheck} />
                ))}
              </ul>
            </ListSection>
          ) : data.notChecked.length > 0 ? (
            <ListSection title={t("health.notChecked.title")} count={data.notChecked.length}>
              <ul className="finding-cards" data-quiet="true">
                {data.notChecked.map((line) => (
                  <li className="finding-card" key={line}>
                    <p>{line}</p>
                  </li>
                ))}
              </ul>
            </ListSection>
          ) : null}
        </div>
      ) : null}
      {checking && card ? (
        <GamesCheck
          cardId={card.id}
          cardLabel={card.label}
          games={games.data ?? []}
          canChange={canChange}
          paused={removing !== null}
          onChecked={remember}
          onAddAgain={canChange && openAdd ? (id) => { setChecking(false); openAdd([id]); } : undefined}
          onRemove={(id) => setRemoving([{ gameId: id, parts: "everything" }])}
          onClose={() => setChecking(false)}
        />
      ) : null}
      {removing ? (
        <RemoveFlow
          items={removing}
          names={{ ...Object.fromEntries(removing.map((item) => [item.gameId, t("games.unnamed")])), ...Object.fromEntries((games.data ?? []).map((g) => [g.id, g.name])) }}
          onClose={() => {
            setRemoving(null);
            fixes.refresh();
          }}
        />
      ) : null}
      {repairing ? (
        <RepairFlow
          gameId={repairing}
          onClose={() => {
            setRepairing(null);
            reload();
          }}
        />
      ) : null}
      {fixes.flows}
    </div>
  );
}
