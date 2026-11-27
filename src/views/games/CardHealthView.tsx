// ./src/views/games/CardHealthView.tsx
/** Card health: green tick or a short list of findings, each with a safe fix button where one exists. */
import { AlertTriangle, CheckCircle2, Info, XCircle } from "lucide-react";
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import { useGamesApi } from "../../api/gamesApi";
import type { HealthFinding, Severity } from "../../api/types";
import { PageHeader } from "../../components/ui";
import { ErrorPanel, JobProgress, Skeleton, useToast } from "../../components/kit";
import { useCardData, useGames, useJob } from "./GamesContext";

const ICONS: Record<Severity, typeof Info> = { ok: CheckCircle2, info: Info, warning: AlertTriangle, problem: XCircle };
const COLOURS: Record<Severity, string> = { ok: "var(--good)", info: "var(--info)", warning: "var(--attention)", problem: "var(--problem)" };

export function overallHealth(findings: HealthFinding[]): "ok" | "attention" {
  return findings.some((f) => f.severity === "warning" || f.severity === "problem") ? "attention" : "ok";
}

export function CardHealthView() {
  const api = useGamesApi();
  const { card } = useGames();
  const toast = useToast();
  const job = useJob();
  const { data, loading, error, reload } = useCardData((id) => api.cardHealth(id));

  const fix = async (finding: HealthFinding) => {
    if (!card || !finding.fixId) return;
    const fixId = finding.fixId;
    const outcome = await job.run((onProgress) => api.runFix(card.id, fixId, onProgress));
    if (outcome) {
      toast.push({ tone: "good", text: t("health.fixed") });
      reload();
    }
  };

  const overall = data ? overallHealth(data) : null;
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
      {error ? <ErrorPanel error={error} onRetry={reload} /> : null}
      {loading && !data ? <Skeleton height={220} /> : null}
      {job.state === "running" ? <JobProgress title={t("health.fixing")} progress={job.progress} reassurance="progress.canUse" /> : null}
      {job.state === "error" && job.error ? <ErrorPanel error={job.error} onRetry={job.reset} /> : null}
      {data ? (
        <>
          <section className="elevated-card add-body health-summary" data-state={overall}>
            {overall === "ok" ? <CheckCircle2 size={34} style={{ color: "var(--good)" }} aria-hidden="true" /> : <AlertTriangle size={34} style={{ color: "var(--attention)" }} aria-hidden="true" />}
            <div>
              <h2>{overall === "ok" ? t("health.ok.title") : t("health.attention.title")}</h2>
              <p>{overall === "ok" ? t("health.ok.body") : t("health.attention.body")}</p>
            </div>
          </section>
          <ul className="finding-list">
            {data.map((f) => {
              const Icon = ICONS[f.severity];
              return (
                <li key={f.id} className="finding-item elevated-card">
                  <Icon size={22} style={{ color: COLOURS[f.severity] }} aria-hidden="true" />
                  <span className="finding-text">
                    {t(`health.code.${f.code}` as StringKey, { count: f.count ?? 0 })}
                    {f.code === "records_broken" ? <small>{t("health.help.broken")}</small> : null}
                  </span>
                  {f.fixId && card?.writable ? (
                    <button type="button" className="btn-secondary" onClick={() => void fix(f)} disabled={job.state === "running"}>
                      {t("health.fix")}
                    </button>
                  ) : null}
                </li>
              );
            })}
          </ul>
        </>
      ) : null}
    </div>
  );
}
