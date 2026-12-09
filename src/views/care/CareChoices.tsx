// ./src/views/care/CareChoices.tsx
/**
 * The checklist of "Make this card current": every thing the engine lists as a choice (Atmosphere, Hekate, each app, the firmware) as a real
 * checkbox, the Home Menu themes as a linked row that follows Atmosphere (it has no box of its own and says so), a start-up file that goes in first for the
 * firmware as a locked row that says why, and a thing that is left alone as an unticked row with "Stop leaving it alone". "Leave this one alone" and
 * the difference between it and unticking are said in words. The engine decides everything (what is a choice, what is locked, what the plan is); this shows
 * it and reports the clicks.
 */
import { t } from "../../i18n";
import type { CarePlan, CarePlanChoice, CarePlanStep } from "../../api/careTypes";
import { Button, Disclosure, StepChecklist, UndoBar } from "../../components/kit";
import type { ChecklistRow, LinkedRow } from "../../components/kit";
import { formatBytes } from "../../api/format";
import { stepLine, versionText } from "./careModel";
import type { EmummcLayout } from "./careModel";
import type { ReviewChoice } from "./useCareChange";

export interface ChoiceControls {
  state: ReviewChoice;
  onToggle: (id: string) => void;
  onLeaveAlone: (id: string, stop: boolean) => void;
  onUndoNote: () => void;
  onDismissNote: () => void;
  /** This app may change the card: "Leave this one alone" writes the card's record. */
  canLeaveAlone: boolean;
}

/**
 * What a step does to the card's files, folded under its row: where an app moves to, the files it adds, replaces or removes (collapsed), that the person's own
 * settings are kept, and why a move is safe. Shown once, inside the row of the thing it belongs to (or under the step when there is no checklist).
 */
export function StepDetails({ step }: { step: CarePlanStep }) {
  if (step.moves.length === 0 && step.changes.length === 0) return null;
  return (
    <>
      {step.moves.map((move) => (
        <span key={move.from} className="care-step-sub care-step-move">
          {t("care.review.move", { folder: move.folder, from: move.from })}
        </span>
      ))}
      {step.changes.length > 0 ? (
        <Disclosure label={t("care.review.files", { count: step.changes_total })}>
          <ul className="care-files">
            {step.changes.map((change) => (
              <li key={change.path}>
                <span className="care-file-action">{t(`care.review.file.${change.action}` as "care.review.file.create")}</span> <span className="care-name">{change.path}</span>
              </li>
            ))}
            {step.changes_total > step.changes.length ? <li>{t("care.review.files.more", { count: step.changes_total - step.changes.length })}</li> : null}
          </ul>
          <p className="job-note">{t("care.review.files.kept")}</p>
          {step.moves.map((move) => (
            <p key={move.from} className="job-note care-move-why">
              {t("care.review.move.why", { why: move.why })}
            </p>
          ))}
        </Disclosure>
      ) : null}
    </>
  );
}

/** The rows the person can tick: the engine's choices (limited to what the change was asked for), each with what its step does when it is in the plan. */
export function choiceRows(plan: CarePlan, controls: ChoiceControls, layout: EmummcLayout = null): ChecklistRow[] {
  const { state } = controls;
  const stepOf = (id: string): CarePlanStep | undefined => plan.steps.find((s) => s.id === id && s.kind !== "cleanup");
  // A thing the engine could not plan is not a tick: it is shown once, as "not updated" (see `NotUpdated`).
  const shown = (c: CarePlanChoice) => c.applicable && (state.scope === null || state.scope.includes(c.id) || c.locked || c.selected || c.left_alone);
  return plan.choices.filter(shown).map((choice) => {
    const step = stepOf(choice.id);
    const line = step ? stepLine(step, layout) : null;
    const ticked = state.selection.includes(choice.id);
    const left = choice.left_alone && choice.left_alone_saved;
    const sub = left ? t("care.choose.leftAlone") : line ? line.sub : ticked ? versionText(choice.from, choice.to, true) : choice.unordered ? t("care.choose.unordered", { to: choice.to ?? "" }) : [t("care.choose.notIncluded"), versionText(choice.from, choice.to, true)].filter(Boolean).join(" · ");
    const showLeaveAction = controls.canLeaveAlone && !choice.locked;
    return {
      id: choice.id,
      name: line && choice.kind === "system" ? line.title : choice.name,
      sub,
      meta: line && line.size ? line.size : step && step.bytes !== null ? formatBytes(step.bytes) : undefined,
      checked: ticked && !choice.left_alone,
      locked: choice.locked ? t("care.choose.locked.system") : null,
      unavailable: choice.left_alone,
      detail: step ? <StepDetails step={step} /> : undefined,
      extra: showLeaveAction ? (
        <Button variant="quiet" size="sm" aria-label={t(left ? "care.choose.stopLeaving.aria" : "care.choose.leaveAlone.aria", { name: choice.name })} disabled={state.busy} onClick={() => controls.onLeaveAlone(choice.id, left)}>
          {t(left ? "care.choose.stopLeaving" : "care.choose.leaveAlone")}
        </Button>
      ) : undefined,
    };
  });
}

/** The Home Menu themes step is not a choice: it follows the step named in its `required_by`, and the row says which. */
export function linkedRows(plan: CarePlan): LinkedRow[] {
  return plan.steps
    .filter((s) => s.kind === "cleanup")
    .map((step) => {
      const count = step.themes.length;
      const because = step.required_by[0];
      const sub = because === "atmosphere" ? t("care.choose.themes.atmosphere", { count }) : because === "system_software" ? t("care.choose.themes.system", { count }) : t("care.choose.themes.asked");
      return {
        id: step.id,
        name: t("care.choose.themes"),
        sub,
        detail: step.themes.some((theme) => theme.name) ? <span className="step-sub">{step.themes.map((theme) => theme.name).filter(Boolean).join(", ")}</span> : null,
      };
    });
}

/** What is behind but cannot be updated, shown once with the reason in three parts: what happened, what is still safe, what to do. Only things that still count as behind can be left alone. */
export function notUpdatedChoices(plan: CarePlan, controls: ChoiceControls): CarePlanChoice[] {
  const { state } = controls;
  return plan.choices.filter((c) => !c.applicable && c.skipped !== null && (state.scope === null || state.scope.includes(c.id)));
}

export function NotUpdated({ plan, controls }: { plan: CarePlan; controls: ChoiceControls }) {
  const rows = notUpdatedChoices(plan, controls);
  if (rows.length === 0) return null;
  return (
    <div className="plan-notes care-not-updated" data-tone="warn">
      <h3>{t("care.review.notUpdated")}</h3>
      <ul>
        {rows.map((choice) => (
          <li key={choice.id}>
            <span className="care-note-name">{choice.name}</span>
            <span className="care-note-what">{choice.skipped?.what_happened}</span> <span className="care-note-safe">{choice.skipped?.still_safe}</span> <span className="care-note-todo">{choice.skipped?.what_to_do}</span>
            {controls.canLeaveAlone && !choice.left_alone ? (
              <span className="step-extra">
                <Button variant="quiet" size="sm" aria-label={t("care.choose.leaveAlone.aria", { name: choice.name })} disabled={controls.state.busy} onClick={() => controls.onLeaveAlone(choice.id, false)}>
                  {t("care.choose.leaveAlone")}
                </Button>
              </span>
            ) : null}
          </li>
        ))}
      </ul>
    </div>
  );
}

export function CareChoices({ plan, controls, layout = null }: { plan: CarePlan; controls: ChoiceControls; layout?: EmummcLayout }) {
  const note = controls.state.note;
  return (
    <div className="care-choices">
      <StepChecklist idPrefix="care-choose" title={t("care.choose.title")} hint={t("care.choose.hint")} rows={choiceRows(plan, controls, layout)} linked={linkedRows(plan)} onToggle={controls.onToggle} busy={controls.state.busy} />
      <p className="job-note">{t("care.choose.difference")}</p>
      {note ? <UndoBar message={t(note.stop ? "care.choose.note.stopped" : "care.choose.note.left", { name: note.name })} onUndo={controls.onUndoNote} onDismiss={controls.onDismissNote} /> : null}
    </div>
  );
}
