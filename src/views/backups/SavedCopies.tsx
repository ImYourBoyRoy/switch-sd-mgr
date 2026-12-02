// ./src/views/backups/SavedCopies.tsx
/**
 * "Saved copies": before the app changes your card's files (Atmosphere, Hekate, homebrew, the boot menu, a game) it keeps what was there. This lists those
 * copies in plain words ("Before the update to your card's files, 1 Dec 2026"), newest first, each with a quiet "Put it back". It is the old undo list under
 * a calmer name: the engine's safety copies and exact undo are unchanged, only the framing is. A copy that is no longer safe to use (the card changed
 * since) says so instead of offering a button.
 */
import { useCallback, useEffect, useState } from "react";
import { FolderClock } from "lucide-react";
import { t } from "../../i18n";
import { formatBytes } from "../../api/format";
import { toUiError, useGamesApi } from "../../api/gamesApi";
import type { CareRunSummary } from "../../api/careTypes";
import type { UiError, UndoEntry } from "../../api/types";
import { Button, ConfirmDialog, ErrorPanel, ItemRow, IconTile, JobProgress, StatusPill, useToast } from "../../components/kit";
import { useCardData, useGames, useJob } from "../games/GamesContext";
import { dateText } from "./backupsModel";

/** One saved copy as the screen shows it. */
export interface SavedCopy {
  id: string;
  /** `delta`: an install, a fix or an emuMMC change (the card writer's own saved bytes); `run`: a change to the card's files (Atmosphere, Hekate, homebrew, the boot menu). */
  kind: "delta" | "run";
  title: string;
  sub: string;
  createdIso: string;
  status: "ready" | "undone" | "blocked";
}

const MARK = "\u0000";

/** What follows the words a description starts with ("Added Garden Friends" with the key `undo.entry.add` gives "Garden Friends"); null when it does not start so. */
const afterWords = (text: string, key: "undo.entry.add" | "undo.entry.update" | "undo.entry.emummc.system"): string | null => {
  const template = t(key, { games: MARK, version: MARK });
  const [before, after = ""] = template.split(MARK);
  if (!text.startsWith(before) || !text.endsWith(after)) return null;
  return text.slice(before.length, text.length - after.length).trim();
};

/** The old description of a change ("Added Garden Friends") as "Before adding Garden Friends". */
export function savedTitle(description: string, when: string): string {
  const added = afterWords(description, "undo.entry.add");
  if (added !== null) return t("saved.before.add", { what: added, when });
  const updated = afterWords(description, "undo.entry.update");
  if (updated !== null) return t("saved.before.update", { what: updated, when });
  if (description === t("undo.entry.fix")) return t("saved.before.fix", { when });
  if (description === t("undo.entry.emummc.restore")) return t("saved.before.restore", { when });
  const system = afterWords(description, "undo.entry.emummc.system");
  if (system !== null) return t("saved.before.system", { version: system, when });
  return t("saved.before.other", { when });
}

/** A change to the card's files as a saved copy. */
export function savedFromRun(run: CareRunSummary): SavedCopy {
  const when = dateText(run.finished_at ?? run.started_at);
  const boot = run.plan_hash.startsWith("boot-");
  const system = run.system_software === "applied" || run.system_software === "writing";
  const title = boot ? t("saved.run.boot", { when }) : system ? t("saved.run.system", { version: run.system_software_target ?? "", when }) : t("saved.run.files", { when });
  return {
    id: run.run,
    kind: "run",
    title,
    sub: boot ? t("saved.run.boot.sub") : t("saved.run.files.sub", { count: run.files_changed }),
    createdIso: run.finished_at ?? run.started_at ?? "",
    status: run.can_undo && run.state === "applied" ? "ready" : "undone",
  };
}

export function SavedCopies({ cardRef, version, writable, onChanged, openGames }: { cardRef: string | null; version: number; writable: boolean; onChanged: () => void; /** "To go back from a finished move, move the game back": My Games is where that button lives. */ openGames: () => void }) {
  const api = useGamesApi();
  const toast = useToast();
  const job = useJob();
  const { card } = useGames();
  const { data: deltas, error: deltaError, reload: reloadDeltas } = useCardData((id) => api.listUndo(id));
  const [runs, setRuns] = useState<CareRunSummary[]>([]);
  const [runError, setRunError] = useState<UiError | null>(null);
  const [pending, setPending] = useState<SavedCopy | null>(null);

  const loadRuns = useCallback(() => {
    if (!cardRef) return;
    api.careRuns(cardRef).then(
      (found) => {
        setRuns(found.runs);
        setRunError(null);
      },
      (raw) => setRunError(toUiError(raw)),
    );
  }, [api, cardRef]);
  useEffect(loadRuns, [loadRuns, version]);

  const hasSystemRun = runs.some((r) => r.system_software === "applied" || r.system_software === "writing");
  const copies: SavedCopy[] = [
    ...runs.filter((r) => r.can_undo && r.state === "applied").map(savedFromRun),
    // The delta of a system software update is part of its run, which puts the emuMMC back first and then the files: it is listed once, as the run.
    ...(deltas ?? [])
      .filter((u: UndoEntry) => u.status !== "undone" && !(hasSystemRun && afterWords(u.description, "undo.entry.emummc.system") !== null))
      .map((u: UndoEntry): SavedCopy => ({ id: u.id, kind: "delta", title: savedTitle(u.description, dateText(new Date(u.createdAt * 1000).toISOString())), sub: u.sizeBytes > 0 ? t("saved.size", { size: formatBytes(u.sizeBytes) }) : t("saved.kept"), createdIso: new Date(u.createdAt * 1000).toISOString(), status: u.status === "blocked" ? "blocked" : "ready" })),
  ].sort((a, b) => b.createdIso.localeCompare(a.createdIso));

  const putBack = async () => {
    if (!cardRef || !card || !pending) return;
    const copy = pending;
    setPending(null);
    const outcome = await job.run(async (onProgress) => {
      if (copy.kind === "run") {
        await api.careUndo(cardRef, copy.id, onProgress);
        return { summary: t("backups.done") };
      }
      return api.undo(card.id, copy.id, onProgress);
    });
    if (outcome) {
      toast.push({ tone: "good", text: t("saved.done") });
      reloadDeltas();
      loadRuns();
      onChanged();
    }
  };

  const error = deltaError ?? runError;
  return (
    <section className="hb-section saved-copies" aria-labelledby="saved-title">
      <div className="hb-head">
        <h2 id="saved-title">{t("saved.title")}</h2>
        <span className="hb-count num">{copies.length}</span>
      </div>
      <p className="care-quiet">{t("saved.lead")}</p>
      {error && copies.length === 0 ? <ErrorPanel error={error} onRetry={() => { reloadDeltas(); loadRuns(); }} /> : null}
      {job.state === "running" ? <JobProgress title={t("saved.working")} progress={job.progress} /> : null}
      {job.state === "error" && job.error ? (
        <ErrorPanel
          error={job.error}
          onRetry={job.reset}
          onAction={(kind) => {
            if (kind === "move_back") {
              job.reset();
              openGames();
            }
          }}
        />
      ) : null}
      {copies.length === 0 && !error ? <p className="care-quiet saved-empty">{t("saved.empty")}</p> : null}
      {copies.length > 0 ? (
        <ul className="item-list">
          {copies.map((copy) => (
            <ItemRow
              key={`${copy.kind}-${copy.id}`}
              art={<IconTile icon={FolderClock} tone="neutral" />}
              name={copy.title}
              sub={copy.sub}
              status={copy.status === "blocked" ? <StatusPill tone="warn">{t("saved.pill.blocked")}</StatusPill> : null}
              action={
                copy.status === "ready" ? (
                  <Button size="sm" variant="quiet" onClick={() => setPending(copy)} disabled={!writable || job.state === "running"}>
                    {t("saved.putBack")}
                  </Button>
                ) : (
                  <span className="timeline-note">{t("saved.blocked")}</span>
                )
              }
            />
          ))}
        </ul>
      ) : null}
      {pending ? <ConfirmDialog title={t("saved.confirm.title")} body={t("saved.confirm.body", { what: pending.title })} confirmLabel={t("saved.putBack")} cancelLabel={t("common.cancel")} onConfirm={() => void putBack()} onCancel={() => setPending(null)} /> : null}
    </section>
  );
}
