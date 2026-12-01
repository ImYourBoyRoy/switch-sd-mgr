// ./src/views/games/CardHealthView.tsx
/**
 * Card health: one summary, then every finding in three plain parts (what happened, what is still safe,
 * what to do), written by the engine and shown as written. A fix button (named for what it removes) appears only when the engine
 * can actually apply the fix; otherwise the finding says what to do.
 */
import { AlertTriangle, CheckCircle2, Info, Lightbulb, XCircle } from "lucide-react";
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import { hasString } from "../../i18n";
import { useGamesApi } from "../../api/gamesApi";
import type { HealthFinding, Severity } from "../../api/types";
import { PageHeader } from "../../components/ui";
import { Badge, Disclosure, ErrorPanel, LoadingPanel } from "../../components/kit";
import { ActionFlow } from "./ActionFlow";
import { RepairFlow } from "./RepairFlow";
import { useMemo, useState } from "react";
import { fixLabel } from "./actionLabels";
import { useCardData, useGames } from "./GamesContext";

const ICONS: Record<Severity, typeof Info> = { ok: CheckCircle2, info: Info, advice: Lightbulb, warning: AlertTriangle, problem: XCircle };
const COLOURS: Record<Severity, string> = { ok: "var(--good)", info: "var(--accent)", advice: "var(--accent)", warning: "var(--warn)", problem: "var(--danger)" };
const TONES: Record<Severity, "good" | "info" | "neutral" | "danger"> = { ok: "good", info: "info", advice: "info", warning: "neutral", problem: "danger" };

/** The title, falling back to the one-line sentence the app knows for the code when the engine gave none. */
function titleOf(f: HealthFinding): string {
  if (f.title) return f.title;
  const key = `health.code.${f.code}`;
  return hasString(key) ? t(key as StringKey, { count: f.count ?? 0 }) : f.code;
}

function FindingItem({ finding, canFix, onFix, names, onRepair }: { finding: HealthFinding; canFix: boolean; onFix: () => void; names: Map<string, string>; onRepair: (gameId: string) => void }) {
  const Icon = ICONS[finding.severity];
  const threePart = Boolean(finding.whatHappened);
  return (
    <li className="finding-item">
      <Icon size={22} style={{ color: COLOURS[finding.severity] }} aria-hidden="true" />
      <div className="finding-body">
        <div className="finding-head">
          <h3>{titleOf(finding)}</h3>
          <Badge tone={TONES[finding.severity]}>{t(`health.severity.${finding.severity}` as StringKey)}</Badge>
        </div>
        {threePart ? (
          <>
            <p className="finding-part" data-part="what">
              <small>{t("error.what")}</small>
              {finding.whatHappened}
            </p>
            {finding.stillSafe ? (
              <p className="finding-part" data-part="safe">
                <small>{t("error.safe")}</small>
                {finding.stillSafe}
              </p>
            ) : null}
            {finding.whatToDo ? (
              <p className="finding-part" data-part="next">
                <small>{t("error.next")}</small>
                {finding.whatToDo}
              </p>
            ) : null}
          </>
        ) : null}
        {finding.code === "records_broken" && !threePart ? <small>{t("health.help.broken")}</small> : null}
        {canFix && finding.repairGameIds && finding.repairGameIds.length > 0 ? (
          <div className="finding-repairs" role="group" aria-label={t("repair.games")}>
            {finding.repairGameIds.map((id) => (
              <button type="button" className="btn-primary" key={id} onClick={() => onRepair(id)}>
                {finding.repairGameIds && finding.repairGameIds.length > 1 ? t("repair.button.for", { name: names.get(id) ?? t("games.unnamed") }) : t("repair.button")}
              </button>
            ))}
          </div>
        ) : null}
        {finding.details && finding.details.length > 0 ? (
          <Disclosure label={t("health.technical")}>
            <pre className="details-box">{finding.details.join("\n")}</pre>
          </Disclosure>
        ) : null}
      </div>
      {finding.fixId && canFix ? (
        <button type="button" className="btn-secondary" onClick={onFix}>
          {fixLabel(finding)}
        </button>
      ) : null}
    </li>
  );
}

export function CardHealthView() {
  const api = useGamesApi();
  const { card } = useGames();
  const { data, loading, error, reload } = useCardData((id) => api.cardHealth(id));
  const firmware = useCardData((id) => api.firmwareStatus(id));
  const games = useCardData((id) => api.listGames(id));
  const names = useMemo(() => new Map((games.data ?? []).map((g) => [g.id, g.name])), [games.data]);
  const [tidying, setTidying] = useState(false);
  const [repairing, setRepairing] = useState<string | null>(null);

  const overall = data?.overall ?? null;
  const SummaryIcon = overall === "good" ? CheckCircle2 : overall === "problem" ? XCircle : AlertTriangle;
  const summaryColour = overall === "good" ? "var(--good)" : overall === "problem" ? "var(--danger)" : "var(--warn)";
  return (
    <div className="view health-view">
      <PageHeader
        title={t("health.title")}
        subtitle={t("health.subtitle")}
        actions={
          <button type="button" className="btn-secondary" onClick={reload}>
            {t("health.check")}
          </button>
        }
      />
      <div className="flow-column">
      {error ? <ErrorPanel error={error} onRetry={reload} /> : null}
      {loading && !data ? <LoadingPanel scene="card" topic="health" rows="plain" rowCount={3} /> : null}
      {data ? (
        <>
          <section className="health-summary" data-state={overall}>
            <SummaryIcon size={28} style={{ color: summaryColour }} aria-hidden="true" />
            <div>
              <h2>{overall === "good" ? t("health.ok.title") : overall === "problem" ? t("health.problem.title") : t("health.attention.title")}</h2>
              <p>{overall === "good" ? t("health.ok.body") : overall === "problem" ? t("health.problem.body") : t("health.attention.body")}</p>
              {firmware.data?.installed ? <p className="drawer-note">{t("health.system", { version: firmware.data.installed })}</p> : firmware.error ? <p className="drawer-note">{t("health.system.unknown")}</p> : null}
            </div>
          </section>
          <ul className="finding-list">
            {data.findings.map((f) => (
              <FindingItem key={f.id} finding={f} canFix={card?.writable ?? false} onFix={() => setTidying(true)} names={names} onRepair={setRepairing} />
            ))}
          </ul>
          {data.notChecked.length > 0 ? (
            <section className="section">
              <h2>{t("health.notChecked.title")}</h2>
              <ul className="part-list">
                {data.notChecked.map((line) => (
                  <li className="part-item" key={line}>
                    {line}
                  </li>
                ))}
              </ul>
            </section>
          ) : null}
        </>
      ) : null}
      </div>
      {repairing ? (
        <RepairFlow
          gameId={repairing}
          onClose={() => {
            setRepairing(null);
            reload();
          }}
        />
      ) : null}
      {tidying ? (
        <ActionFlow
          request={{ kind: "fix" }}
          onClose={() => {
            setTidying(false);
            reload();
          }}
        />
      ) : null}
    </div>
  );
}
