// ./src/views/games/GamesCheck.tsx
/**
 * "Check my games" as ONE side panel (like every other flow): before (what it does, that it only reads, how big it is, that card changes wait), running (the shared long-job
 * panel: percentage, bytes read, the game in hand, time left, a safe Stop), then the result (`GamesCheckResult`). It is read only and never changes a card; the buttons on a
 * result only open the screens that already review and then act. Reusable: My Games hosts it, Card health hosts it, the palette opens it through My Games.
 */
import { useMemo } from "react";
import { Clock, Eye, Gamepad2, RefreshCw, ShieldCheck, ShieldOff } from "lucide-react";
import { t } from "../../i18n";
import type { Game, GamesCheck as GamesCheckValue } from "../../api/types";
import { Button, Drawer, ErrorPanel, JobProgress, SummaryPanel } from "../../components/kit";
import { GamesCheckResult } from "./GamesCheckResult";
import { estimateCheck, gamesProgress, sizeSentences } from "./gamesCheckModel";
import { useGamesCheckRun } from "./useGamesCheck";

export interface GamesCheckProps {
  cardId: string;
  cardLabel: string;
  /** The games the screen already holds: they say how big the check is and which pictures to draw. */
  games: readonly Game[];
  /** Check only these games (application ids); everything installed when absent. */
  only?: string[];
  /** Whether the card's games may be changed. Without it a result offers no buttons for adding or removing. */
  canChange: boolean;
  onClose: () => void;
  /** Called with every finished check, so the screen can remember its summary. */
  onChecked?: (check: GamesCheckValue) => void;
  /** Opens the existing Add games flow with this game chosen. */
  onAddAgain?: (applicationId: string) => void;
  /** Opens the existing removal review for this game. */
  onRemove?: (applicationId: string) => void;
  /** Another window is open on top (the removal review): this one keeps its place and draws nothing until it is closed. */
  paused?: boolean;
}

export function GamesCheck({ cardId, cardLabel, games, only, canChange, onClose, onChecked, onAddAgain, onRemove, paused = false }: GamesCheckProps) {
  const { phase, progress, start, stop } = useGamesCheckRun(cardId, only, onChecked);
  const estimate = useMemo(() => estimateCheck(games, only), [games, only]);
  const icons = useMemo(() => new Map(games.map((g) => [g.id, g.iconUrl])), [games]);
  const single = only?.length === 1 ? games.find((g) => g.id === only[0]) : undefined;
  const label = single ? t("gcheck.title.game", { name: single.name, card: cardLabel }) : t("gcheck.title", { card: cardLabel });

  if (paused) return null;
  // Games taken off the card since (through the removal review) are no longer listed as needing a look.
  const stillThere = (id: string) => games.length === 0 || games.some((g) => g.id === id && !g.archived);
  const shown = phase.kind === "result" ? { ...phase.check, games: phase.check.games.filter((g) => g.status === "archived" || stillThere(g.applicationId)) } : null;
  const counts = gamesProgress(progress);
  const lines = sizeSentences(estimate);
  const sizeLine = lines.length > 1 ? lines[0] : null;
  const timeLine = lines[lines.length - 1];

  return (
    <Drawer label={label} onClose={onClose} locked={phase.kind === "running"}>
      {phase.kind === "before" ? (
        <>
          <p>{single ? t("gcheck.before.what.game") : t("gcheck.before.what")}</p>
          <ul className="gcheck-facts">
            <li>
              <Eye size={18} aria-hidden="true" />
              <span>{t("gcheck.before.safe")}</span>
            </li>
            {sizeLine ? (
              <li>
                <Gamepad2 size={18} aria-hidden="true" />
                <span>{sizeLine}</span>
              </li>
            ) : null}
            <li>
              <Clock size={18} aria-hidden="true" />
              <span>{timeLine}</span>
            </li>
          </ul>
          <p className="drawer-note">{t("gcheck.before.wait")}</p>
          <div className="wizard-footer">
            <Button size="lg" onClick={onClose}>
              {t("gcheck.notNow")}
            </Button>
            <Button variant="primary" size="lg" icon={<ShieldCheck size={18} aria-hidden="true" />} onClick={() => void start()}>
              {t("gcheck.start")}
            </Button>
          </div>
        </>
      ) : null}
      {phase.kind === "running" ? (
        <JobProgress
          title={t("gcheck.running.title")}
          progress={progress}
          onCancel={stop}
          hints={counts ? <p className="gcheck-count num">{t("gcheck.running.games", { done: counts.done, count: counts.total })}</p> : null}
        />
      ) : null}
      {phase.kind === "stopped" ? (
        <>
          <SummaryPanel id="gcheck-stopped-title" compact mood="neutral" icon={ShieldOff} title={t("gcheck.stopped.title")}>
            <p>{t("gcheck.stopped.body")}</p>
          </SummaryPanel>
          <Footer onClose={onClose} onAgain={() => void start()} primary="again" />
        </>
      ) : null}
      {phase.kind === "error" ? (
        <>
          <ErrorPanel error={phase.error} onRetry={() => void start()} />
          <Footer onClose={onClose} primary="done" />
        </>
      ) : null}
      {shown ? (
        <>
          <GamesCheckResult check={shown} icons={icons} actions={{ canChange, onAddAgain, onRemove }} />
          <Footer onClose={onClose} onAgain={() => void start()} primary="done" />
        </>
      ) : null}
    </Drawer>
  );
}

/** Check again and Done: one of them is the filled button, never both. */
function Footer({ onClose, onAgain, primary }: { onClose: () => void; onAgain?: () => void; primary: "again" | "done" }) {
  return (
    <div className="wizard-footer">
      {onAgain ? (
        <Button size="lg" variant={primary === "again" ? "primary" : "secondary"} icon={<RefreshCw size={18} aria-hidden="true" />} onClick={onAgain}>
          {t("gcheck.again")}
        </Button>
      ) : (
        <span />
      )}
      <Button size="lg" variant={primary === "done" ? "primary" : "secondary"} onClick={onClose}>
        {t("common.done")}
      </Button>
    </div>
  );
}
