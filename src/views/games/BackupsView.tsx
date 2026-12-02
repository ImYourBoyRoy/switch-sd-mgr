// ./src/views/games/BackupsView.tsx
/**
 * Backups and undo: the changes that can still be put back (an install, an update, a tidy-up). A finished move
 * or removal has no undo: going back from a move is moving the game back (that is what the message says, with a
 * button to My Games), and a removal is final.
 */
import { useState } from "react";
import { t } from "../../i18n";
import { formatBytes, relativeTime } from "../../api/format";
import { useGamesApi } from "../../api/gamesApi";
import type { UndoEntry } from "../../api/types";
import { History, Undo2 } from "lucide-react";
import { Button, ConfirmDialog, EmptyState, ErrorPanel, JobProgress, LoadingPanel, ScreenHead, StatusPill, SummaryPanel, Timeline, TimelineEntry, useToast } from "../../components/kit";
import { useCardData, useGames, useJob } from "./GamesContext";

export function BackupsView({ openGames }: { openGames: () => void }) {
  const api = useGamesApi();
  const { card } = useGames();
  const toast = useToast();
  const job = useJob();
  const { data, loading, error, reload } = useCardData((id) => api.listUndo(id));
  const [pending, setPending] = useState<UndoEntry | null>(null);

  const putBack = async () => {
    if (!card || !pending) return;
    const entry = pending;
    setPending(null);
    const outcome = await job.run((onProgress) => api.undo(card.id, entry.id, onProgress));
    if (outcome) {
      toast.push({ tone: "good", text: t("backups.done") });
      reload();
    }
  };

  const writable = card?.writable ?? false;
  const cardName = card?.label ?? "";
  const canCount = data ? data.filter((u) => u.canUndo).length : 0;
  return (
    <div className="view care-view backups-view">
      <ScreenHead title={t("backups.title")} subtitle={t("backups.subtitle")} />
      {error ? <ErrorPanel error={error} onRetry={reload} /> : null}
      {loading && !data ? <LoadingPanel scene="bar" size="sm" rows="plain" rowCount={3} /> : null}
      {job.state === "running" ? <JobProgress title={t("backups.undo")} progress={job.progress} /> : null}
      {job.state === "error" && job.error ? (
        <ErrorPanel
          error={job.error}
          onRetry={job.reset}
          onAction={(kind) => {
            // "To go back, move the game back": My Games is where the move button lives.
            if (kind === "move_back") {
              job.reset();
              openGames();
            }
          }}
        />
      ) : null}
      {data ? (
        <div className="care-body">
          {data.length > 0 ? <SummaryPanel id="backups-summary-title" mood={canCount > 0 ? "behind" : "neutral"} icon={History} title={canCount > 0 ? t("backups.summary.title", { count: canCount, card: cardName }) : t("backups.summary.title.none", { card: cardName })}>
            <p>{t(canCount > 0 ? "backups.summary.line" : "backups.summary.line.none")}</p>
          </SummaryPanel> : null}
          {data.length === 0 ? <EmptyState icon={<History size={28} aria-hidden="true" />} title={t("backups.empty.title")} body={t("backups.empty.body")} /> : null}
          {data.length > 0 ? (
            <Timeline label={t("backups.title")}>
              {data.map((u) => (
                <TimelineEntry
                  key={u.id}
                  title={u.description}
                  when={relativeTime(u.createdAt)}
                  meta={u.sizeBytes > 0 ? t("backups.size", { size: formatBytes(u.sizeBytes) }) : undefined}
                  tone={u.canUndo ? "accent" : u.status === "blocked" ? "warn" : "neutral"}
                  status={u.canUndo ? <StatusPill tone="accent">{t("backups.pill.can")}</StatusPill> : u.status === "blocked" ? <StatusPill tone="warn">{t("backups.pill.blocked")}</StatusPill> : <StatusPill tone="neutral">{t("backups.pill.done")}</StatusPill>}
                  action={
                    u.canUndo ? (
                      <Button size="sm" icon={<Undo2 size={16} aria-hidden="true" />} onClick={() => setPending(u)} disabled={!writable || job.state === "running"}>
                        {t("backups.undo")}
                      </Button>
                    ) : (
                      <span className="timeline-note">{t(u.status === "blocked" ? "backups.blocked" : "backups.undone")}</span>
                    )
                  }
                />
              ))}
            </Timeline>
          ) : null}
        </div>
      ) : null}
      {pending ? <ConfirmDialog title={t("backups.confirm.title")} body={t("backups.confirm.body", { what: pending.description })} confirmLabel={t("backups.undo")} cancelLabel={t("common.cancel")} onConfirm={() => void putBack()} onCancel={() => setPending(null)} /> : null}
    </div>
  );
}
