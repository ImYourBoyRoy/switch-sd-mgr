// ./src/views/care/CareChange.tsx
/**
 * The panel that carries one change to a card from plan to result: the plan ("say before"), the staged work with real counts, the result
 * ("show after": what changed, what was checked, an Undo) and the three-part error. The engine decides everything; this shows it. While the files
 * are going onto the card the panel cannot be closed by accident.
 */
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import type { CareApplyView, CarePlan, CareUndoView } from "../../api/careTypes";
import type { UiError } from "../../api/types";
import { Button, Disclosure, Drawer, ErrorPanel, ErrorParts, JobProgress, LoadingPanel, StatusPill, UndoBar } from "../../components/kit";
import { CareReview, FirmwareNext, confirmWords } from "./CareReview";
import type { EmummcLayout } from "./careModel";
import { CareStageStrip, careStopState } from "./CareStageStrip";
import type { CareChangeControls } from "./useCareChange";

/** The engine's own three parts for a refusal or a stopped change (the care commands write them in plain words); the generic kind text otherwise. */
export function CareError({ error, onRetry, retryLabel }: { error: UiError; onRetry?: () => void; /** The retry button's words when "Try again" would be wrong (a partly finished update is planned again, not repeated). */ retryLabel?: string }) {
  if (!error.detail || !error.stillSafe) return <ErrorPanel error={error} onRetry={onRetry} />;
  return (
    <ErrorParts what={error.detail} safe={error.stillSafe} next={error.hint ?? t("error.unknown.next")} calm={error.kind === "cancelled" || error.kind === "protected"}>
      {onRetry && error.kind !== "protected" ? (
        <div className="error-actions">
          <Button variant="primary" onClick={onRetry}>
            {retryLabel ?? t("common.tryAgain")}
          </Button>
        </div>
      ) : null}
    </ErrorParts>
  );
}

function Result({ applied, plan, onUndo, onClose, layout }: { applied: CareApplyView; plan: CarePlan | null; onUndo: () => void; onClose: () => void; layout: EmummcLayout }) {
  const v = applied.verify;
  const odd = v.items.filter((i) => i.state !== "current" && i.state !== "ahead");
  const changed = applied.files_written;
  const system = applied.emummc;
  return (
    <section className="care-result" aria-labelledby="care-result-title">
      <StatusPill tone={v.now_current ? "good" : "warn"}>{t(v.now_current ? "care.done.eyebrow" : "care.done.eyebrow.differs")}</StatusPill>
      <h2 className="plan-headline" id="care-result-title">
        {v.now_current ? t("care.done.headline") : t("care.done.headline.differs")}
      </h2>
      {v.items.length > 0 || system ? (
        <ul className="care-after">
          {v.items.map((item) => (
            <li key={item.id} data-state={item.state}>
              <span className="care-after-main">
                <span className="care-name">{item.name}</span>
                <span className="care-sub">{[item.found ?? item.expected, t(`care.done.item.${item.state}` as StringKey)].filter(Boolean).join(" · ")}</span>
              </span>
              <StatusPill tone={item.state === "current" || item.state === "ahead" ? "good" : "warn"}>{t(item.state === "current" || item.state === "ahead" ? "result.step.ok" : "result.step.look")}</StatusPill>
            </li>
          ))}
          {system ? (
            <li data-state={system.verified.ok ? "current" : "behind"}>
              <span className="care-after-main">
                <span className="care-name">{t("care.review.step.system.emummc", { version: system.target })}</span>
                <span className="care-sub">{t(system.verified.ok ? "care.done.system.checked" : "care.done.system.look")}</span>
              </span>
              <StatusPill tone={system.verified.ok ? "good" : "warn"}>{t(system.verified.ok ? "result.step.ok" : "result.step.look")}</StatusPill>
            </li>
          ) : null}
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
      {plan?.firmware?.route === "emummc" ? <FirmwareNext plan={plan} afterwards layout={layout} /> : null}
      {system ? <p className="job-note">{t("care.done.emummc.undo")}</p> : null}
      {applied.themes_switched_off > 0 ? <p className="care-review-themes">{t("care.done.themes", { count: applied.themes_switched_off })}</p> : null}
      {odd.length > 0 || v.verify.mismatches.length > 0 ? (
        <Disclosure>
          <pre className="details-box">{[...odd.map((i) => `${i.name}: ${i.state}`), ...v.verify.mismatches.map((m) => `${m.path}: ${m.problem}`)].join("\n")}</pre>
        </Disclosure>
      ) : null}
      <UndoBar message={t(system ? "care.done.undoMessage.system" : "care.done.undoMessage")} onUndo={onUndo} onDismiss={onClose} />
      <p className="job-note">{t("care.done.undoKept")}</p>
      <p className="care-eject">{t("care.done.eject")}</p>
      <Button variant="primary" size="lg" onClick={onClose}>
        {t("common.done")}
      </Button>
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
      {result.system_software_put_back ? <p>{t("care.undo.done.system")}</p> : null}
      <Button variant="primary" size="lg" onClick={onClose}>
        {t("common.done")}
      </Button>
    </section>
  );
}

export function CareChange({ flow, confirmLabel, cardName, canLeaveAlone = true, layout = null }: { flow: CareChangeControls; confirmLabel: string; cardName: string; /** How the card keeps its emuMMC (`files` or `partition`), from its status: the words follow it. */ layout?: EmummcLayout; /** The card may be changed: "Leave this one alone" is offered. */ canLeaveAlone?: boolean }) {
  const { state, progress } = flow;
  if (state.phase === "idle") return null;
  const working = state.phase === "working" || state.phase === "undoing";
  // While files go onto the card (or are being put back) the panel does not close by accident; Stop is offered only while nothing is on the card yet.
  const canStop = state.phase === "working" && careStopState(progress?.stage ?? "") === "stop";
  const steps = [t("care.work.get"), t("care.work.write"), t("care.work.checked")];
  return (
    <Drawer label={state.label} onClose={flow.close} locked={working}>
      {state.phase === "planning" ? <LoadingPanel scene="stages" title={t("care.change.planning")} /> : null}
      {state.phase === "review" ? (
        <CareReview
          plan={state.plan}
          confirmLabel={confirmWords(state.plan, confirmLabel, Boolean(state.choose))}
          onConfirm={flow.confirm}
          onBack={flow.close}
          onApproveEmpty={() => flow.start(state.label, ["system_software"], true)}
          layout={layout}
          choose={state.choose ? { state: state.choose, onToggle: flow.toggle, onLeaveAlone: flow.leaveAlone, onUndoNote: flow.undoLeaveAlone, onDismissNote: flow.dismissNote, canLeaveAlone } : undefined}
        />
      ) : null}
      {state.phase === "working" && state.plan.firmware ? <CareStageStrip title={t(state.plan.firmware.route === "emummc" ? "care.work.title.emummc" : "care.work.title.firmware", { name: cardName })} progress={progress} emummc={state.plan.firmware.route === "emummc"} onCancel={flow.stop} /> : null}
      {state.phase === "working" && !state.plan.firmware ? <JobProgress title={t("care.work.title", { name: cardName })} progress={progress} steps={steps} onCancel={canStop ? flow.stop : undefined} /> : null}
      {state.phase === "undoing" ? <JobProgress title={t("care.undo.title")} progress={progress} /> : null}
      {state.phase === "done" ? <Result layout={layout} applied={state.applied} plan={state.plan} onUndo={() => flow.undo(state.applied.undo_id, state.label, state.applied)} onClose={flow.close} /> : null}
      {state.phase === "undone" ? <Undone result={state.result} onClose={flow.close} /> : null}
      {state.phase === "error" ? (
        <>
          <CareError error={state.error} onRetry={state.error.kind === "protected" ? undefined : flow.retry} retryLabel={state.error.kind === "partly_updated" ? t("care.error.planAgain") : undefined} />
          <Button onClick={flow.close}>{t("plan.back")}</Button>
        </>
      ) : null}
    </Drawer>
  );
}
