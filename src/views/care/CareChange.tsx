// ./src/views/care/CareChange.tsx
/**
 * The panel that carries one change to a card from plan to result: the plan ("say before"), the staged work with real counts, the result
 * ("show after": what changed, what was checked, an Undo) and the three-part error. The engine decides everything; this shows it. While the files
 * are going onto the card the panel cannot be closed by accident.
 */
import { Check, CircleAlert } from "lucide-react";
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import type { CareApplyView, CarePlan, CareUndoView } from "../../api/careTypes";
import type { UiError } from "../../api/types";
import { Disclosure, Drawer, ErrorPanel, JobProgress, LoadingPanel, UndoBar } from "../../components/kit";
import { CareReview, FirmwareNext } from "./CareReview";
import { CareStageStrip } from "./CareStageStrip";
import type { CareChangeControls } from "./useCareChange";

/** The engine's own three parts for a refusal or a stopped change (the care commands write them in plain words); the generic kind text otherwise. */
export function CareError({ error, onRetry }: { error: UiError; onRetry?: () => void }) {
  if (!error.detail || !error.stillSafe) return <ErrorPanel error={error} onRetry={onRetry} />;
  return (
    <section className="error-panel" data-tone={error.kind === "cancelled" || error.kind === "protected" ? "calm" : "problem"} role="alert">
      <div className="error-block" data-part="what">
        <h3>{t("error.what")}</h3>
        <p>{error.detail}</p>
      </div>
      <div className="error-block" data-part="safe">
        <h3>{t("error.safe")}</h3>
        <p>{error.stillSafe}</p>
      </div>
      <div className="error-block" data-part="next">
        <h3>{t("error.next")}</h3>
        <p>{error.hint ?? t("error.unknown.next")}</p>
      </div>
      {onRetry && error.kind !== "protected" ? (
        <div className="error-actions">
          <button type="button" className="btn-primary" onClick={onRetry}>
            {t("common.tryAgain")}
          </button>
        </div>
      ) : null}
    </section>
  );
}

function Result({ applied, plan, onUndo, onClose }: { applied: CareApplyView; plan: CarePlan | null; onUndo: () => void; onClose: () => void }) {
  const v = applied.verify;
  const odd = v.items.filter((i) => i.state !== "current" && i.state !== "ahead");
  const changed = applied.files_written;
  return (
    <section className="care-result" aria-labelledby="care-result-title">
      <h2 className="plan-headline" id="care-result-title">
        {v.now_current ? t("care.done.headline") : t("care.done.headline.differs")}
      </h2>
      {v.items.length > 0 ? (
        <ul className="care-after">
          {v.items.map((item) => (
            <li key={item.id} data-state={item.state}>
              {item.state === "current" || item.state === "ahead" ? <Check size={16} strokeWidth={2.25} aria-hidden="true" /> : <CircleAlert size={16} strokeWidth={2.25} aria-hidden="true" />}
              <span className="care-name">{item.name}</span>
              <span className="care-sub">{[item.found ?? item.expected, t(`care.done.item.${item.state}` as StringKey)].filter(Boolean).join(" · ")}</span>
            </li>
          ))}
        </ul>
      ) : null}
      <p>
        {t("care.done.files", { count: changed, removed: applied.files_removed })}
        {v.now_current && v.verify.mismatches.length === 0 ? ` ${t("care.done.checked")}` : ""}
      </p>
      {plan?.firmware && plan.firmware.route !== "emummc" ? (
        <>
          <p className="care-done-firmware">{t("care.done.firmware")}</p>
          <FirmwareNext plan={plan} afterwards />
        </>
      ) : null}
      {plan?.firmware?.route === "emummc" ? <FirmwareNext plan={plan} afterwards /> : null}
      {applied.emummc?.undo_file ? <p className="job-note">{t("care.done.emummc.undo", { file: applied.emummc.undo_file })}</p> : null}
      {applied.themes_switched_off > 0 ? <p className="care-review-themes">{t("care.done.themes", { count: applied.themes_switched_off })}</p> : null}
      {odd.length > 0 || v.verify.mismatches.length > 0 ? (
        <Disclosure>
          <pre className="details-box">{[...odd.map((i) => `${i.name}: ${i.state}`), ...v.verify.mismatches.map((m) => `${m.path}: ${m.problem}`)].join("\n")}</pre>
        </Disclosure>
      ) : null}
      <UndoBar message={t("care.done.undoMessage")} onUndo={onUndo} onDismiss={onClose} />
      <p className="job-note">{t("care.done.undoKept")}</p>
      <p className="care-eject">{t("care.done.eject")}</p>
      <button type="button" className="btn-primary" onClick={onClose}>
        {t("common.done")}
      </button>
    </section>
  );
}

function Undone({ result, onClose }: { result: CareUndoView; onClose: () => void }) {
  return (
    <section className="care-result" aria-labelledby="care-undone-title">
      <h2 className="plan-headline" id="care-undone-title">
        {t("care.undo.done")}
      </h2>
      <p>{result.state === "rolled_back" && result.files_restored + result.files_removed + result.themes_switched_on === 0 ? t("care.undo.done.stopped") : t("care.undo.done.detail", { restored: result.files_restored, removed: result.files_removed, themes: result.themes_switched_on })}</p>
      <button type="button" className="btn-primary" onClick={onClose}>
        {t("common.done")}
      </button>
    </section>
  );
}

export function CareChange({ flow, confirmLabel, cardName }: { flow: CareChangeControls; confirmLabel: string; cardName: string }) {
  const { state, progress } = flow;
  if (state.phase === "idle") return null;
  const working = state.phase === "working" || state.phase === "undoing";
  // While files go onto the card (or are being put back) the panel does not close by accident; Stop is offered only while nothing is on the card yet.
  const canStop = state.phase === "working" && !/^(save|write|finish|verify|restore|step-[12])/.test(progress?.stage ?? "");
  const steps = [t("care.work.get"), t("care.work.write"), t("care.work.checked")];
  return (
    <Drawer label={state.label} onClose={flow.close} locked={working}>
      {state.phase === "planning" ? <LoadingPanel scene="stages" title={t("care.change.planning")} /> : null}
      {state.phase === "review" ? <CareReview plan={state.plan} confirmLabel={confirmLabel} onConfirm={flow.confirm} onBack={flow.close} onApproveEmpty={() => flow.start(state.label, ["system_software"], true)} /> : null}
      {state.phase === "working" && state.plan.firmware ? <CareStageStrip title={t("care.work.title.firmware", { name: cardName })} progress={progress} onCancel={canStop ? flow.stop : undefined} /> : null}
      {state.phase === "working" && !state.plan.firmware ? <JobProgress title={t("care.work.title", { name: cardName })} progress={progress} steps={steps} onCancel={canStop ? flow.stop : undefined} /> : null}
      {state.phase === "undoing" ? <JobProgress title={t("care.undo.title")} progress={progress} /> : null}
      {state.phase === "done" ? <Result applied={state.applied} plan={state.plan} onUndo={() => flow.undo(state.applied.undo_id, state.label, state.applied)} onClose={flow.close} /> : null}
      {state.phase === "undone" ? <Undone result={state.result} onClose={flow.close} /> : null}
      {state.phase === "error" ? (
        <>
          <CareError error={state.error} onRetry={state.error.kind === "protected" ? undefined : flow.retry} />
          <button type="button" className="btn-secondary" onClick={flow.close}>
            {t("plan.back")}
          </button>
        </>
      ) : null}
    </Drawer>
  );
}
