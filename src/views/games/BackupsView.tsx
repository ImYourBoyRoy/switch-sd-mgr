// ./src/views/games/BackupsView.tsx
/**
 * Backups and undo: the changes that can still be put back (an install, an update, a tidy-up). A finished move
 * or removal has no undo: going back from a move is moving the game back (that is what the message says, with a
 * button to My Games), and a removal is final.
 */
import { useState } from "react";
import { History } from "lucide-react";
import { t } from "../../i18n";
import { formatBytes, relativeTime } from "../../api/format";
import { useGamesApi } from "../../api/gamesApi";
import type { UndoEntry } from "../../api/types";
import { PageHeader } from "../../components/ui";
import { ConfirmDialog, EmptyState, ErrorPanel, JobProgress, Skeleton, useToast } from "../../components/kit";
import { useCardData, useGames, useJob } from "./GamesContext";

function UndoStatusText({ entry }: { entry: UndoEntry }) {
  if (entry.status === "blocked") return <span className="drawer-note">{t("backups.blocked")}</span>;
  return <span className="drawer-note">{t("backups.undone")}</span>;
}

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
  return (
    <div className="view backups-view">
      <PageHeader title={t("backups.title")} subtitle={t("backups.subtitle")} />
      {error ? <ErrorPanel error={error} onRetry={reload} /> : null}
      {loading && !data ? <Skeleton height={160} /> : null}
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
      {data && data.length === 0 ? <EmptyState icon={<History size={30} />} title={t("backups.empty.title")} body={t("backups.empty.body")} /> : null}
      {data && data.length > 0 ? (
        <ul className="finding-list">
          {data.map((u) => (
            <li key={u.id} className="finding-item elevated-card">
              <History size={22} aria-hidden="true" />
              <span className="finding-text">
                {u.description}
                <small>
                  {relativeTime(u.createdAt)}
                  {u.sizeBytes > 0 ? ` · ${t("backups.size", { size: formatBytes(u.sizeBytes) })}` : ""}
                </small>
              </span>
              {u.canUndo ? (
                <button type="button" className="btn-secondary" onClick={() => setPending(u)} disabled={!writable || job.state === "running"}>
                  {t("backups.undo")}
                </button>
              ) : (
                <UndoStatusText entry={u} />
              )}
            </li>
          ))}
        </ul>
      ) : null}

      {pending ? <ConfirmDialog title={t("backups.confirm.title")} body={t("backups.confirm.body", { what: pending.description })} confirmLabel={t("backups.undo")} cancelLabel={t("common.cancel")} onConfirm={() => void putBack()} onCancel={() => setPending(null)} /> : null}
    </div>
  );
}
