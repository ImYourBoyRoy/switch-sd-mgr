// ./src/views/restore/RestoreChange.tsx
/**
 * The panel that carries one restore from the comparison to the result, the same shape as every other change to a card: the comparison (read-only,
 * minutes, with the bytes, a clock and an honest "about N minutes left"), "Before you confirm" (how many places differ, how much would be written, what
 * the backup's checksum file said, what is replaced, what stays, that Undo is available), a typed confirmation of the card's name, the work in four
 * stages (the writing cannot be stopped, and it says so), "After: done and checked" with an Undo, and the three-part error. The engine decides
 * everything; this only shows it. The panel cannot be closed by accident while the card is being read or written.
 */
import { useState } from "react";
import { CheckCircle2, Eye, ShieldCheck } from "lucide-react";
import { t } from "../../i18n";
import { clock, formatBytes } from "../../api/format";
import type { EmummcRestore } from "../../api/restoreTypes";
import type { JobProgress } from "../../api/types";
import { Button, ConfirmDialog, Drawer, JobProgress as SimpleProgress, StageStrip, StatusPill, UndoBar } from "../../components/kit";
import type { StageDef } from "../../components/kit";
import { useStageSeconds } from "../../hooks/useStageSeconds";
import { CareError } from "../care/CareChange";
import { timeLine } from "../care/CareStageStrip";
import { useReachedStage } from "../care/useReachedStage";
import { RESTORE_STAGES, restoreCanStop, restoreStageOf, reviewSentence, versionsLine } from "./restoreModel";
import type { RestoreStage } from "./restoreModel";
import type { RestoreControls } from "./useRestore";

/** The engine's bytes (`done` of `total`) as a fraction and words; no count yet is "getting started". */
function byteProgress(progress: JobProgress | null): { fraction: number | null; text: string } {
  if (progress && typeof progress.done === "number" && typeof progress.total === "number" && progress.total > 0) {
    const done = Math.min(progress.done, progress.total);
    return { fraction: done / progress.total, text: t("care.stage.bytes", { done: formatBytes(done), total: formatBytes(progress.total) }) };
  }
  return { fraction: null, text: t("care.stage.waiting") };
}

/** The four stages with the engine's real bytes, a clock, and an honest line about stopping. `again` is the comparison that is made once more before anything is written. */
function RestoreStrip({ title, progress, again, onStop }: { title: string; progress: JobProgress | null; again: boolean; onStop: () => void }) {
  const named = progress ? restoreStageOf(progress.stage) : null;
  const current = useReachedStage<RestoreStage>(named, RESTORE_STAGES);
  const clocks = useStageSeconds(current);
  const { fraction, text } = current === "write" ? { fraction: null, text: t("care.stage.waiting") } : byteProgress(progress);
  const defs: StageDef[] = RESTORE_STAGES.map((stage) => ({ id: stage, label: t(`restore.stage.${stage}`) }));
  const canStop = progress ? restoreCanStop(progress.stage) : true;
  return (
    <StageStrip
      title={title}
      stages={defs}
      current={current}
      nowText={t(`restore.stage.title.${current}`)}
      countText={text}
      fraction={fraction}
      message={progress?.message || t("care.stage.waiting")}
      timeText={timeLine(clocks.stage, fraction)}
      hints={current === "compare" ? <p className="job-note">{t(again ? "restore.hint.again" : "restore.hint.compare")}</p> : current === "write" ? <p className="job-note">{t("restore.hint.write")}</p> : null}
      stop={canStop ? { kind: "stop", onStop } : { kind: "none", why: t("restore.nostop") }}
    />
  );
}

function Review({ plan, cardName, onConfirm, onBack }: { plan: EmummcRestore; cardName: string; onConfirm: () => void; onBack: () => void }) {
  const nothing = plan.outcome === "nothing_to_do";
  const versions = versionsLine(plan);
  return (
    <section className="plan-review restore-review" aria-labelledby="restore-review-headline">
      <p className="plan-eyebrow">
        <StatusPill tone="neutral" icon={<Eye size={14} strokeWidth={2.5} aria-hidden="true" />}>
          {t("plan.eyebrow")}
        </StatusPill>
        <span>{t("plan.eyebrow.note")}</span>
      </p>
      <h2 className="plan-headline" id="restore-review-headline">
        {reviewSentence(plan, cardName)}
      </h2>
      {versions ? <p>{versions}</p> : null}
      {nothing ? (
        <p>{t("restore.review.nothing.detail")}</p>
      ) : (
        <>
          <div className="plan-notes" data-tone="warn">
            <h3>{t("restore.review.replaced.title")}</h3>
            <ul>
              <li>
                <span className="care-note-what">{t("restore.review.replaced")}</span> <span className="care-note-todo">{t("restore.review.replaced.todo")}</span>
              </li>
            </ul>
          </div>
          <p className="job-note">{t(plan.checksum.status === "match" ? "restore.review.checksum.match" : "restore.review.checksum.absent")}</p>
          <p className="job-note">{t("restore.review.time", { time: clock(plan.compared_seconds) })}</p>
          <p className="plan-reassure">
            <ShieldCheck size={18} aria-hidden="true" /> {t("restore.review.keep")} {t("restore.review.undo")}
          </p>
        </>
      )}
      <div className="wizard-footer">
        <Button size="lg" onClick={onBack}>
          {nothing ? t("common.done") : t("plan.back")}
        </Button>
        {nothing ? null : (
          <Button variant="danger" size="lg" icon={<CheckCircle2 size={18} aria-hidden="true" />} onClick={onConfirm}>
            {t("restore.review.confirm")}
          </Button>
        )}
      </div>
    </section>
  );
}

function Result({ applied, onUndo, onClose }: { applied: EmummcRestore; onUndo: () => void; onClose: () => void }) {
  const checked = applied.verified?.ok === true;
  return (
    <section className="care-result" aria-labelledby="restore-result-title">
      <StatusPill tone={checked ? "good" : "warn"}>{t(checked ? "care.done.eyebrow" : "care.done.eyebrow.differs")}</StatusPill>
      <h2 className="plan-headline" id="restore-result-title">
        {t(checked ? "restore.done.headline" : "restore.done.headline.differs")}
      </h2>
      <p>{checked ? t("restore.done.checked", { areas: applied.verified?.ranges_checked ?? applied.ranges_to_write, size: formatBytes(applied.verified?.bytes_checked ?? applied.bytes_to_write) }) : applied.summary}</p>
      {applied.image_version ? <p>{t("restore.done.version", { version: applied.image_version })}</p> : null}
      {applied.undo_file ? (
        <>
          <UndoBar message={t("restore.done.undoMessage")} onUndo={onUndo} onDismiss={onClose} />
          <p className="job-note">{t("restore.done.undoKept")}</p>
        </>
      ) : null}
      <p className="care-eject">{t("restore.done.console")}</p>
      <Button variant="primary" size="lg" onClick={onClose}>
        {t("common.done")}
      </Button>
    </section>
  );
}

export function RestoreChange({ flow, cardName }: { flow: RestoreControls; cardName: string }) {
  const { state, progress } = flow;
  const [asking, setAsking] = useState(false);
  if (state.phase === "idle") return null;
  const busy = state.phase === "comparing" || state.phase === "working" || state.phase === "undoing";
  const label = state.phase === "undone" ? t("care.undo.title") : t("restore.drawer.title", { name: cardName });
  return (
    <>
      <Drawer label={label} onClose={flow.close} locked={busy}>
        {state.phase === "comparing" ? <RestoreStrip title={t("restore.compare.title", { name: cardName })} progress={progress} again={false} onStop={flow.stop} /> : null}
        {state.phase === "review" ? <Review plan={state.plan} cardName={cardName} onConfirm={() => setAsking(true)} onBack={flow.close} /> : null}
        {state.phase === "working" ? <RestoreStrip title={t("restore.work.title", { name: cardName })} progress={progress} again onStop={flow.stop} /> : null}
        {state.phase === "undoing" ? <SimpleProgress title={t("care.undo.title")} progress={progress} /> : null}
        {state.phase === "done" ? <Result applied={state.applied} onUndo={flow.undo} onClose={flow.close} /> : null}
        {state.phase === "undone" ? (
          <section className="care-result" aria-labelledby="restore-undone-title">
            <h2 className="plan-headline" id="restore-undone-title">
              {t("restore.undo.done")}
            </h2>
            <p>{t("restore.undo.done.detail")}</p>
            <Button variant="primary" size="lg" onClick={flow.close}>
              {t("common.done")}
            </Button>
          </section>
        ) : null}
        {state.phase === "error" ? (
          <>
            <CareError error={state.error} onRetry={state.error.kind === "protected" ? undefined : flow.retry} retryLabel={state.where === "work" ? t("restore.error.planAgain") : undefined} />
            <Button onClick={flow.close}>{t("plan.back")}</Button>
          </>
        ) : null}
      </Drawer>
      {asking && state.phase === "review" ? (
        <ConfirmDialog
          title={t("restore.confirm.title")}
          body={t("restore.confirm.body", { name: cardName })}
          confirmLabel={t("restore.confirm.button")}
          cancelLabel={t("common.cancel")}
          requireText={cardName}
          typeLabel={t("restore.confirm.type", { name: cardName })}
          onConfirm={() => {
            setAsking(false);
            flow.confirm();
          }}
          onCancel={() => setAsking(false)}
        />
      ) : null}
    </>
  );
}
