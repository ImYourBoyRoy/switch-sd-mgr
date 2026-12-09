// ./src/views/own/OwnFilesChange.tsx
/**
 * The panel that carries "Your own files" from plan to result, the same shape as every other change to a card: "Before you confirm" (the sentence, what
 * is in the folder by kind, what is left out and why in three parts, that Undo is available), the work with real steps, "After: done and checked"
 * (every file read back, an Undo) and the three-part error. The other direction (keep what is on the card in the folder) is the same panel with its own
 * short review. The engine decides everything; this only shows it. While files are being written the panel cannot be closed by accident.
 */
import { CheckCircle2, Eye, ShieldCheck } from "lucide-react";
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import type { OwnApplyView, OwnFilesView, OwnSaveView } from "../../api/ownTypes";
import { Button, Disclosure, Drawer, JobProgress, LoadingPanel, StatusPill, UndoBar } from "../../components/kit";
import { CareError } from "../care/CareChange";
import type { OwnFlow } from "./useOwnFiles";

const KIND: Record<string, StringKey> = {
  theme: "ownfiles.kind.theme",
  script: "ownfiles.kind.script",
  boot_picture: "ownfiles.kind.boot_picture",
  payload: "ownfiles.kind.payload",
  app: "ownfiles.kind.app",
  other: "ownfiles.kind.other",
};
const STATE: Record<string, StringKey> = { same: "ownfiles.file.same", missing: "ownfiles.file.missing", different: "ownfiles.file.different" };

function Eyebrow() {
  return (
    <p className="plan-eyebrow">
      <StatusPill tone="neutral" icon={<Eye size={14} strokeWidth={2.5} aria-hidden="true" />}>
        {t("plan.eyebrow")}
      </StatusPill>
      <span>{t("plan.eyebrow.note")}</span>
    </p>
  );
}

function Review({ plan, onConfirm, onBack, onReplace }: { plan: OwnFilesView; onConfirm: () => void; onBack: () => void; onReplace: (replace: boolean) => void }) {
  const { counts } = plan;
  return (
    <section className="plan-review own-review" aria-labelledby="own-plan-headline">
      <Eyebrow />
      <h2 className="plan-headline" id="own-plan-headline">
        {plan.sentence}
      </h2>
      {plan.groups.length > 0 ? (
        <div className="own-block">
          <h3>{t("ownfiles.plan.groups")}</h3>
          <ul className="own-groups" aria-label={t("ownfiles.plan.groups")}>
            {plan.groups.map((g) => (
              <li key={g.kind}>
                <span className="care-after-main">
                  <span className="care-name">{t(KIND[g.kind] ?? "ownfiles.kind.other")}</span>
                  <span className="care-sub">{t("ownfiles.group.sub", { same: g.same, missing: g.missing, different: g.different })}</span>
                </span>
                <StatusPill tone="neutral">{g.total}</StatusPill>
              </li>
            ))}
          </ul>
        </div>
      ) : null}
      {counts.different > 0 ? (
        <label className="own-replace">
          <input type="checkbox" checked={plan.replace_different} onChange={(event) => onReplace(event.target.checked)} />
          <span>
            {t("ownfiles.replace.label", { count: counts.different })}
            <span className="care-sub">{t("ownfiles.replace.note")}</span>
          </span>
        </label>
      ) : null}
      {plan.left_out.length > 0 ? (
        <div className="plan-notes" data-tone="warn">
          <h3>{t("ownfiles.leftout.title")}</h3>
          <ul>
            {plan.left_out.map((n) => (
              <li key={n.path}>
                <span className="care-note-what">{n.what_happened}</span> {n.still_safe} <span className="care-note-todo">{n.what_to_do}</span>
              </li>
            ))}
          </ul>
        </div>
      ) : null}
      {plan.executable ? (
        <p className="plan-reassure">
          <ShieldCheck size={18} aria-hidden="true" /> {plan.undo}
        </p>
      ) : null}
      {plan.files.length > 0 ? (
        <Disclosure label={t("ownfiles.files.label")}>
          <ul className="own-files">
            {plan.files.map((f) => (
              <li key={f.path} data-state={f.state}>
                <span className="own-file-path">{f.path}</span>
                <span className="care-sub">{t(STATE[f.state] ?? "ownfiles.file.same")}</span>
              </li>
            ))}
          </ul>
        </Disclosure>
      ) : null}
      <div className="wizard-footer">
        <Button size="lg" onClick={onBack}>
          {t("plan.back")}
        </Button>
        {plan.executable ? (
          <Button variant="primary" size="lg" icon={<CheckCircle2 size={18} aria-hidden="true" />} onClick={onConfirm}>
            {t("ownfiles.confirm", { count: counts.will_put })}
          </Button>
        ) : null}
      </div>
    </section>
  );
}

function Result({ applied, onUndo, onClose }: { applied: OwnApplyView; onUndo: () => void; onClose: () => void }) {
  const checked = applied.verified.ok;
  return (
    <section className="care-result" aria-labelledby="own-result-title">
      <StatusPill tone={checked ? "good" : "warn"}>{t(checked ? "care.done.eyebrow" : "care.done.eyebrow.differs")}</StatusPill>
      <h2 className="plan-headline" id="own-result-title">
        {t(checked ? "ownfiles.done.headline" : "ownfiles.done.headline.differs")}
      </h2>
      <p>{checked ? t("ownfiles.done.checked", { count: applied.verified.checked }) : applied.summary}</p>
      <UndoBar message={t("ownfiles.done.undoMessage")} onUndo={onUndo} onDismiss={onClose} />
      <p className="job-note">{t("care.done.undoKept")}</p>
      <p className="care-eject">{t("ownfiles.done.console")}</p>
      <Button variant="primary" size="lg" onClick={onClose}>
        {t("common.done")}
      </Button>
    </section>
  );
}

function SaveReview({ plan, onConfirm, onBack }: { plan: OwnSaveView; onConfirm: () => void; onBack: () => void }) {
  return (
    <section className="plan-review own-review" aria-labelledby="own-save-headline">
      <Eyebrow />
      <h2 className="plan-headline" id="own-save-headline">
        {plan.sentence}
      </h2>
      {plan.files.length > 0 ? (
        <ul className="own-files">
          {plan.files.map((f) => (
            <li key={f.path} data-state={f.state}>
              <span className="own-file-path">{f.rel}</span>
              <span className="care-sub">{t(f.state === "missing" ? "ownfiles.file.missing" : "ownfiles.file.same")}</span>
            </li>
          ))}
        </ul>
      ) : null}
      <p className="plan-reassure">
        <ShieldCheck size={18} aria-hidden="true" /> {t("ownfiles.save.reassure")}
      </p>
      <div className="wizard-footer">
        <Button size="lg" onClick={onBack}>
          {t("plan.back")}
        </Button>
        {plan.executable ? (
          <Button variant="primary" size="lg" icon={<CheckCircle2 size={18} aria-hidden="true" />} onClick={onConfirm}>
            {t("ownfiles.save.confirm", { count: plan.new })}
          </Button>
        ) : null}
      </div>
    </section>
  );
}

export function OwnFilesChange({ flow, cardName }: { flow: OwnFlow; cardName: string }) {
  const { state, progress } = flow;
  if (state.phase === "idle") return null;
  const working = state.phase === "working" || state.phase === "undoing" || state.phase === "saving";
  const saving = state.phase === "save-planning" || state.phase === "save-review" || state.phase === "saving" || state.phase === "saved" || (state.phase === "error" && (state.where === "save" || state.where === "save-plan"));
  const label = state.phase === "undone" ? t("care.undo.title") : saving ? t("ownfiles.save.title") : t("ownfiles.title");
  return (
    <Drawer label={label} onClose={flow.close} locked={working}>
      {state.phase === "planning" ? <LoadingPanel scene="stages" title={t("ownfiles.planning")} /> : null}
      {state.phase === "review" ? <Review plan={state.plan} onConfirm={flow.confirm} onBack={flow.close} onReplace={(replace) => flow.start(replace)} /> : null}
      {state.phase === "working" ? <JobProgress title={t("ownfiles.work.title", { name: cardName })} progress={progress} steps={[t("ownfiles.work.save"), t("ownfiles.work.write"), t("ownfiles.work.check")]} /> : null}
      {state.phase === "undoing" ? <JobProgress title={t("care.undo.title")} progress={progress} /> : null}
      {state.phase === "done" ? <Result applied={state.applied} onUndo={() => flow.undo(state.applied)} onClose={flow.close} /> : null}
      {state.phase === "undone" ? (
        <section className="care-result" aria-labelledby="own-undone-title">
          <h2 className="plan-headline" id="own-undone-title">
            {t("ownfiles.undo.done")}
          </h2>
          <p>{t("ownfiles.undo.done.detail")}</p>
          <Button variant="primary" size="lg" onClick={flow.close}>
            {t("common.done")}
          </Button>
        </section>
      ) : null}
      {state.phase === "save-planning" ? <LoadingPanel scene="stages" title={t("ownfiles.save.planning")} /> : null}
      {state.phase === "save-review" ? <SaveReview plan={state.plan} onConfirm={flow.confirmSave} onBack={flow.close} /> : null}
      {state.phase === "saving" ? <JobProgress title={t("ownfiles.save.work.title")} progress={progress} /> : null}
      {state.phase === "saved" ? (
        <section className="care-result" aria-labelledby="own-saved-title">
          <h2 className="plan-headline" id="own-saved-title">
            {t("ownfiles.save.done.headline")}
          </h2>
          <p>{state.result.added.length > 0 ? t("ownfiles.save.done.detail", { count: state.result.added.length }) : t("ownfiles.save.done.none")}</p>
          <Button variant="primary" size="lg" onClick={flow.close}>
            {t("common.done")}
          </Button>
        </section>
      ) : null}
      {state.phase === "error" ? (
        <>
          <CareError error={state.error} onRetry={state.error.kind === "protected" ? undefined : flow.retry} />
          <Button onClick={flow.close}>{t("plan.back")}</Button>
        </>
      ) : null}
    </Drawer>
  );
}
