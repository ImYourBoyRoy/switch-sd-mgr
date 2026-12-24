// ./src/views/games/QueueView.tsx
/**
 * Waiting list: jobs lined up from other tools (the command line, an assistant). One primary button runs them
 * all after the person has read the list; a job that stopped (or only needs its old copy tidied) is retried by
 * running the list again, which carries on where it stopped.
 */
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import { useGamesApi } from "../../api/gamesApi";
import type { QueueEntry, QueueState } from "../../api/types";
import { CircleAlert, CircleCheck, CirclePause, Hourglass, Loader } from "lucide-react";
import type { LucideIcon } from "lucide-react";
import { Badge, Button, Disclosure, EmptyState, ErrorPanel, IconTile, ItemRow, JobProgress, LoadingPanel, ScreenHead, useToast } from "../../components/kit";
import type { IconTone } from "../../components/kit";
import { ItemList } from "../care/CareRows";
import { useCardData, useGames, useJob } from "./GamesContext";

const TONES: Record<QueueState, "good" | "info" | "neutral" | "danger"> = { waiting: "neutral", working: "info", ready: "info", finishing: "info", done: "good", attention: "danger", stopped: "neutral" };
const ICON: Record<QueueState, { icon: LucideIcon; tone: IconTone }> = {
  waiting: { icon: Hourglass, tone: "neutral" },
  working: { icon: Loader, tone: "accent" },
  ready: { icon: Hourglass, tone: "accent" },
  finishing: { icon: Loader, tone: "accent" },
  done: { icon: CircleCheck, tone: "good" },
  attention: { icon: CircleAlert, tone: "danger" },
  stopped: { icon: CirclePause, tone: "neutral" },
};

function helpOf(entry: QueueEntry): string | null {
  if (entry.state === "finishing") return t("queue.help.finishing");
  if (entry.state === "attention" || entry.state === "stopped") return t("queue.help.attention");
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
    <div className="view care-view queue-view">
      <ScreenHead title={t("queue.title")} subtitle={t("queue.subtitle")} />
      {error ? <ErrorPanel error={error} onRetry={reload} /> : null}
      {loading && !data ? <LoadingPanel scene="bar" size="sm" rows="plain" rowCount={3} /> : null}
      {job.state === "running" ? <JobProgress title={t("queue.running.title")} progress={job.progress} onCancel={job.cancel} /> : null}
      {job.state === "error" && job.error ? <ErrorPanel error={job.error} onRetry={() => { job.reset(); void run(); }} /> : null}
      {data && data.length === 0 ? <EmptyState icon={<Hourglass size={28} aria-hidden="true" />} title={t("queue.empty.title")} body={t("queue.empty.body")} /> : null}
      {data && data.length > 0 ? (
        <div className="care-body">
          <ItemList>
            {data.map((i) => {
              const help = helpOf(i);
              return (
                <ItemRow
                  key={i.id}
                  art={<IconTile icon={ICON[i.state].icon} tone={ICON[i.state].tone} />}
                  name={i.what}
                  sub={
                    <>
                      {t("queue.card", { card: i.cardLabel })}
                      {help ? <span className="item-help">{help}</span> : null}
                      {i.note ? (
                        <span className="item-help">
                          <Disclosure label={t("error.details")}>
                            <pre className="details-box">{i.note}</pre>
                          </Disclosure>
                        </span>
                      ) : null}
                    </>
                  }
                  lean={i.state === "attention" ? "update" : "quiet"}
                  status={<Badge tone={TONES[i.state]}>{t(`queue.state.${i.state}` as StringKey)}</Badge>}
                />
              );
            })}
          </ItemList>
          <div className="wizard-footer">
            {finished > 0 ? (
              <Button onClick={() => void clear()} disabled={job.state === "running"}>
                {t("queue.clear")}
              </Button>
            ) : (
              <span />
            )}
            {open.length > 0 ? (
              <div className="footer-group">
                <p className="job-note">{t("queue.summary", { count: open.length })}</p>
                {!writable ? <p className="job-note">{t("queue.lookOnly")}</p> : null}
                <Button variant="primary" size="lg" onClick={() => void run()} disabled={!writable || job.state === "running"}>
                  {needsRetry ? t("queue.retry") : t("queue.run")}
                </Button>
              </div>
            ) : null}
          </div>
        </div>
      ) : null}
    </div>
  );
}
