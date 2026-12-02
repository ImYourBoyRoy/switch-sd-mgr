// ./src/views/backups/BackupMake.tsx
/**
 * The panel that carries one backup from the plan to the result: "Before you confirm" (which emuMMC, how it is kept, how big the file is, where it goes, how
 * much is free and that 15 GB always stays free, how long it may take, what is written down about the card and the console), the work in two stages
 * (copying the emuMMC, then reading the copy back; Stop deletes what was made), "After: done and checked", and the three-part error. The card is only read;
 * the engine decides everything (the space rule, the folder, the refusals); this only shows it.
 */
import { CheckCircle2, Eye, ShieldCheck } from "lucide-react";
import { t } from "../../i18n";
import { clock, formatBytes } from "../../api/format";
import type { EmummcBackupPlan } from "../../api/backupTypes";
import type { JobProgress } from "../../api/types";
import { Button, Drawer, LoadingPanel, StageStrip, StatusPill } from "../../components/kit";
import type { StageDef } from "../../components/kit";
import { useStageSeconds } from "../../hooks/useStageSeconds";
import { CareError } from "../care/CareChange";
import { timeLine } from "../care/CareStageStrip";
import { useReachedStage } from "../care/useReachedStage";
import { BACKUP_STAGES, backupStageOf } from "./backupsModel";
import type { BackupStage } from "./backupsModel";
import type { MakeControls } from "./useBackups";

function byteProgress(progress: JobProgress | null): { fraction: number | null; text: string } {
  if (progress && typeof progress.done === "number" && typeof progress.total === "number" && progress.total > 0) {
    const done = Math.min(progress.done, progress.total);
    return { fraction: done / progress.total, text: t("care.stage.bytes", { done: formatBytes(done), total: formatBytes(progress.total) }) };
  }
  return { fraction: null, text: t("care.stage.waiting") };
}

function BackupStrip({ title, progress, onStop }: { title: string; progress: JobProgress | null; onStop: () => void }) {
  const named = progress ? backupStageOf(progress.stage) : null;
  const current = useReachedStage<BackupStage>(named, BACKUP_STAGES);
  const clocks = useStageSeconds(current);
  const { fraction, text } = byteProgress(progress);
  const defs: StageDef[] = BACKUP_STAGES.map((stage) => ({ id: stage, label: t(`backups.stage.${stage}`) }));
  return (
    <StageStrip
      title={title}
      stages={defs}
      current={current}
      nowText={t(`backups.stage.title.${current}`)}
      countText={text}
      fraction={fraction}
      message={progress?.message || t("care.stage.waiting")}
      timeText={timeLine(clocks.stage, fraction)}
      hints={<p className="job-note">{t(current === "copy" ? "backups.hint.copy" : "backups.hint.check")}</p>}
      stop={{ kind: "stop", onStop }}
    />
  );
}

/** "About 12 to 33 minutes", or one number when the two are the same. */
function minutesText(plan: EmummcBackupPlan): string {
  return plan.minutes_low === plan.minutes_high ? t("backups.make.time.one", { minutes: plan.minutes_low }) : t("backups.make.time.range", { low: plan.minutes_low, high: plan.minutes_high });
}

function Review({ plan, cardName, onConfirm, onBack }: { plan: EmummcBackupPlan; cardName: string; onConfirm: () => void; onBack: () => void }) {
  const code = plan.console.fingerprint;
  return (
    <section className="plan-review backup-review" aria-labelledby="backup-review-headline">
      <p className="plan-eyebrow">
        <StatusPill tone="neutral" icon={<Eye size={14} strokeWidth={2.5} aria-hidden="true" />}>
          {t("plan.eyebrow")}
        </StatusPill>
        <span>{t("plan.eyebrow.note")}</span>
      </p>
      <h2 className="plan-headline" id="backup-review-headline">
        {t("backups.make.headline", { name: cardName, size: formatBytes(plan.image_bytes) })}
      </h2>
      <dl className="backup-facts">
        <div>
          <dt>{t("backups.make.what")}</dt>
          <dd>{t(plan.kind === "files" ? "backups.make.what.files" : "backups.make.what.partition", { size: formatBytes(plan.emummc_bytes) })}</dd>
        </div>
        <div>
          <dt>{t("backups.make.where")}</dt>
          <dd>
            {t("backups.make.where.body", { folder: plan.folder })} {plan.free_bytes !== null ? t("backups.make.free", { free: formatBytes(plan.free_bytes), reserve: formatBytes(plan.reserve_bytes) }) : t("backups.make.free.unknown")}
          </dd>
        </div>
        <div>
          <dt>{t("backups.make.time")}</dt>
          <dd>{t("backups.make.time.body", { time: minutesText(plan) })}</dd>
        </div>
        <div>
          <dt>{t("backups.make.recorded")}</dt>
          <dd>{code ? t("backups.make.recorded.body", { card: plan.card_identity.label ?? cardName, console: code }) : t("backups.make.recorded.noCode", { card: plan.card_identity.label ?? cardName })}</dd>
        </div>
        {plan.firmware_version ? (
          <div>
            <dt>{t("backups.make.firmware")}</dt>
            <dd>{t("backups.make.firmware.body", { version: plan.firmware_version })}</dd>
          </div>
        ) : null}
      </dl>
      {!code ? (
        <div className="plan-notes" data-tone="warn">
          <h3>{t("backups.make.noCode.title")}</h3>
          <p>{t("backups.make.noCode.body")}</p>
        </div>
      ) : null}
      {!plan.enough_space ? (
        <div className="plan-notes" data-tone="danger" role="alert">
          <h3>{t("backups.make.space.title")}</h3>
          <p>{plan.free_bytes === null ? t("backups.make.space.unknown") : t("backups.make.space.body", { more: formatBytes(plan.short_by_bytes ?? 0), size: formatBytes(plan.image_bytes), reserve: formatBytes(plan.reserve_bytes) })}</p>
        </div>
      ) : null}
      <p className="plan-reassure">
        <ShieldCheck size={18} aria-hidden="true" /> {t("backups.make.reassure")}
      </p>
      <div className="wizard-footer">
        <Button size="lg" onClick={onBack}>
          {t("plan.back")}
        </Button>
        <Button variant="primary" size="lg" icon={<CheckCircle2 size={18} aria-hidden="true" />} onClick={onConfirm} disabled={!plan.enough_space}>
          {t("backups.make.confirm")}
        </Button>
      </div>
    </section>
  );
}

export function BackupMake({ flow, cardName }: { flow: MakeControls; cardName: string }) {
  const { state, progress } = flow;
  if (state.phase === "idle") return null;
  const busy = state.phase === "working";
  return (
    <Drawer label={t("backups.make.drawer", { name: cardName })} onClose={flow.close} locked={busy}>
      {state.phase === "planning" ? <LoadingPanel scene="bar" size="sm" rows="plain" rowCount={3} /> : null}
      {state.phase === "review" ? <Review plan={state.plan} cardName={cardName} onConfirm={flow.confirm} onBack={flow.close} /> : null}
      {state.phase === "working" ? <BackupStrip title={t("backups.make.work", { name: cardName })} progress={progress} onStop={flow.stop} /> : null}
      {state.phase === "done" ? (
        <section className="care-result" aria-labelledby="backup-result-title">
          <StatusPill tone="good">{t("care.done.eyebrow")}</StatusPill>
          <h2 className="plan-headline" id="backup-result-title">
            {t("backups.done.headline")}
          </h2>
          <p>{t("backups.done.body", { size: formatBytes(state.made.manifest.image.bytes), time: clock(state.made.copy_seconds + state.made.verify_seconds) })}</p>
          <p className="job-note">{t("backups.done.where", { folder: state.plan.folder })}</p>
          <p className="care-eject">{t("backups.done.next")}</p>
          <Button variant="primary" size="lg" onClick={flow.close}>
            {t("common.done")}
          </Button>
        </section>
      ) : null}
      {state.phase === "error" ? (
        <>
          <CareError error={state.error} onRetry={state.error.kind === "protected" || state.error.kind === "cancelled" ? undefined : flow.retry} retryLabel={state.where === "work" ? t("backups.error.planAgain") : undefined} />
          <Button onClick={flow.close}>{t("plan.back")}</Button>
        </>
      ) : null}
    </Drawer>
  );
}
