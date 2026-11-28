// ./src/views/games/QueueView.tsx
/**
 * Waiting list: jobs lined up from other tools (the command line, an assistant). One primary button runs them
 * all after the person has read the list; a job that stopped (or only needs its old copy tidied) is retried by
 * running the list again, which carries on where it stopped.
 */
import { ListChecks } from "lucide-react";
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import { useGamesApi } from "../../api/gamesApi";
import type { QueueEntry, QueueState } from "../../api/types";
import { PageHeader } from "../../components/ui";
import { Badge, Disclosure, EmptyState, ErrorPanel, JobProgress, Skeleton, useToast } from "../../components/kit";
import { useCardData, useGames, useJob } from "./GamesContext";

const TONES: Record<QueueState, "good" | "info" | "neutral" | "danger"> = { waiting: "neutral", working: "info", ready: "info", finishing: "info", done: "good", attention: "danger", stopped: "neutral" };

function Help({ entry }: { entry: QueueEntry }) {
  if (entry.state === "finishing") return <small>{t("queue.help.finishing")}</small>;
  if (entry.state === "attention" || entry.state === "stopped") return <small>{t("queue.help.attention")}</small>;
  return null;
}

export function QueueView() {
  const api = useGamesApi();
  const { card } = useGames();
  const toast = useToast();
  const job = useJob();
  const { data, loading, error, reload } = useCardData(() => api.listQueue());

  const run = async () => {
    const outcome = await job.run(async (onProgress) => {
      const result = await api.runQueue(onProgress);
      return { summary: result.summary };
    });
    if (outcome) toast.push({ tone: "good", text: outcome.summary });
    reload();
  };

  const clear = async () => {
    await api.clearQueue();
    reload();
  };

  const open = (data ?? []).filter((i) => i.state !== "done");
  const finished = (data ?? []).length - open.length;
  const needsRetry = open.some((i) => i.state === "attention" || i.state === "finishing" || i.state === "stopped");
  const writable = card?.writable ?? false;
  return (
    <div className="view queue-view">
      <PageHeader title={t("queue.title")} subtitle={t("queue.subtitle")} />
      {error ? <ErrorPanel error={error} onRetry={reload} /> : null}
      {loading && !data ? <Skeleton height={160} /> : null}
      {job.state === "running" ? <JobProgress title={t("queue.running.title")} progress={job.progress} onCancel={job.cancel} /> : null}
      {job.state === "error" && job.error ? <ErrorPanel error={job.error} onRetry={() => { job.reset(); void run(); }} /> : null}
      {data && data.length === 0 ? <EmptyState icon={<ListChecks size={30} />} title={t("queue.empty.title")} body={t("queue.empty.body")} /> : null}
      {data && data.length > 0 ? (
        <>
          <ul className="finding-list" aria-label={t("queue.title")}>
            {data.map((i) => (
              <li key={i.id} className="finding-item elevated-card">
                <ListChecks size={22} aria-hidden="true" />
                <div className="finding-body">
                  <h3>{i.what}</h3>
                  <Badge tone={TONES[i.state]}>{t(`queue.state.${i.state}` as StringKey)}</Badge>
                  <small>{t("queue.card", { card: i.cardLabel })}</small>
                  <Help entry={i} />
                  {i.note ? (
                    <Disclosure label={t("error.details")}>
                      <pre className="details-box">{i.note}</pre>
                    </Disclosure>
                  ) : null}
                </div>
              </li>
            ))}
          </ul>
          <div className="wizard-footer">
            {finished > 0 ? (
              <button type="button" className="btn-secondary" onClick={() => void clear()} disabled={job.state === "running"}>
                {t("queue.clear")}
              </button>
            ) : (
              <span />
            )}
            {open.length > 0 ? (
              <div>
                <p className="job-note">{t("queue.summary", { count: open.length })}</p>
                <button type="button" className="btn-primary" onClick={() => void run()} disabled={!writable || job.state === "running"}>
                  {needsRetry ? t("queue.retry") : t("queue.run")}
                </button>
              </div>
            ) : null}
          </div>
        </>
      ) : null}
    </div>
  );
}
