// ./src/views/care/CareReview.tsx
/**
 * "Say before": what making a card current will do, in one sentence and a short list, before anything is written. The sentence comes from the
 * engine's numbers (what is updated or added, how big, which Home Menu themes are switched off first and why), then the steps in the real order
 * with where each file comes from, the space check, what was left out and why (the engine's own three parts), what is kept, and that Undo is
 * available. One primary button confirms; nothing happens until it is pressed.
 */
import { CheckCircle2, Eye, ShieldCheck, Trash2 } from "lucide-react";
import { t } from "../../i18n";
import { BackupFirstNotice } from "../backups/BackupFirstNotice";
import { formatBytes } from "../../api/format";
import type { CarePlan, CarePlanNote, CarePlanStep } from "../../api/careTypes";
import type { SpaceCheck } from "../../api/types";
import { Button, Disclosure, SpaceCheckBar, StatusPill } from "../../components/kit";
import { isRemovalOnly, isTidyPlan, removalsIn, stepLine } from "./careModel";
import type { EmummcLayout } from "./careModel";
import { CareChoices, NoteClue, NotUpdated, ReplaceButton, ReplaceSafe, StepDetails, notUpdatedChoices } from "./CareChoices";
import type { ChoiceControls } from "./CareChoices";
import { tidyWhat } from "./CareTidy";

/** The engine's space guess in the shape the shared space bar takes. */
export function spaceOf(plan: CarePlan): SpaceCheck {
  return { storage: "card", neededBytes: plan.space.needed_bytes, freeBytes: plan.space.free_bytes, overByBytes: plan.space.over_by_bytes, fits: plan.space.fits, suggestions: [] };
}

/** Findings that are good news or nothing to act on: they are not listed as "left out". */
const QUIET = new Set(["already_current", "nothing_to_do", "not_newer", "files_identical", "already_placed"]);

/** How many things could not be updated (the findings that are not good news): with nothing to do, this is what the headline says instead of "everything checks out". */
function couldNotCount(plan: CarePlan): number {
  return plan.left_out.filter((n) => !QUIET.has(n.code)).length;
}

/** The first sentence: what is updated (and how many of those move into their own folder), what is added, how big. With nothing to do it says so, and if things were skipped it does not say everything checks out. */
export function reviewSentence(plan: CarePlan, layout: EmummcLayout = null): string {
  const { updates, adds, bytes, system, moves } = plan.sentence;
  // A tidy-up (Card health) is told as what goes, in the app's own words and the engine's counts: never as apps taken off.
  if (isTidyPlan(plan)) return t("care.review.tidy.sentence", { what: tidyWhat(plan) });
  const removes = plan.sentence.removes ?? removalsIn(plan).length;
  const parts: string[] = [];
  if (removes > 0) parts.push(t("care.review.part.removes", { count: removes }));
  if (updates > 0) parts.push(t("care.review.part.updates", { count: updates }) + (moves > 0 ? ` ${t("care.review.part.moved", { count: moves })}` : ""));
  if (adds > 0) parts.push(t("care.review.part.adds", { count: adds }));
  if (system) parts.push(t(plan.firmware?.route === "emummc" ? (layout === "files" ? "care.review.part.systemEmummc.files" : "care.review.part.systemEmummc") : "care.review.part.system", { version: system }));
  if (parts.length === 0) {
    const skipped = couldNotCount(plan);
    // A removal that could not be planned says so in its own words (the reasons are in the notes below).
    if (skipped > 0 && plan.left_out.some((n) => n.code.startsWith("remove_"))) return t("care.review.nothing.remove", { count: skipped });
    return skipped > 0 ? t("care.review.nothing.skipped", { count: skipped }) : t("care.review.nothing");
  }
  // A removal downloads nothing: no size to give. Its settings and saves stay, said once in its own line.
  const what = parts.join(` ${t("common.and")} `);
  const freed = plan.sentence.freed_bytes ?? 0;
  if (bytes > 0) return t("care.review.sentence", { what, size: formatBytes(bytes) });
  return freed > 0 ? t("care.review.sentence.freed", { what, size: formatBytes(freed) }) : t("care.review.sentence.nosize", { what });
}

/**
 * The confirm button names what it will do and how many things: "Update 3 things", "Add 2 things", "Apply 4 changes". A single named thing ("Update sys-patch")
 * and the firmware (its own sentence) keep the label they were opened with.
 */
export function confirmWords(plan: CarePlan, label: string, choosing = false): string {
  if ((label !== t("care.action.makeCurrent") && !choosing) || plan.sentence.system || plan.firmware) return label;
  const { updates, adds } = plan.sentence;
  const count = updates + adds;
  if (count <= 0) return label;
  return t(adds === 0 ? "care.confirm.update" : updates === 0 ? "care.confirm.add" : "care.confirm.apply", { count });
}

/**
 * The steps in the order they are applied (the Home Menu themes first, the start-up files, the apps, the emuMMC last), each with where it comes from and its size. With a checklist
 * the details (files, moves, why it is safe) are under each ticked row, so here they are left out and the list is only the order, folded away.
 */
function StepList({ steps, details, layout }: { steps: CarePlanStep[]; details: boolean; layout: EmummcLayout }) {
  return (
    <ol className="care-steps">
      {steps.map((step) => {
        const line = stepLine(step, layout);
        return (
          <li key={step.id} className="care-step" data-kind={step.kind} data-action={step.action}>
            <span className="care-step-main">
              <span className="care-step-name">{line.title}</span>
              <span className="care-step-sub">{line.sub}</span>
              {step.kind === "cleanup" && step.themes.some((theme) => theme.name) ? <span className="care-step-sub">{step.themes.map((theme) => theme.name).filter(Boolean).join(", ")}</span> : null}
              {details ? <StepDetails step={step} /> : null}
            </span>
            <span className="care-step-size num">{line.size}</span>
          </li>
        );
      })}
    </ol>
  );
}

function Notes({ title, notes, tone, onReplace, busy = false }: { title: string; notes: CarePlanNote[]; tone: "danger" | "warn" | "calm"; /** "Use the newest build" for a note that offers it. */ onReplace?: (id: string) => void; busy?: boolean }) {
  if (notes.length === 0) return null;
  return (
    <div className="plan-notes" data-tone={tone} role={tone === "danger" ? "alert" : undefined}>
      <h3>{title}</h3>
      <ul>
        {notes.map((note) => (
          <li key={`${note.code}-${note.item ?? ""}`}>
            <span className="care-note-what">{note.what_happened}</span> <span className="care-note-safe">{note.still_safe}</span> <span className="care-note-todo">{note.what_to_do}</span>
            <NoteClue note={note} />
            {note.replace_id && onReplace ? (
              <span className="step-extra">
                <ReplaceButton note={note} busy={busy} onReplace={onReplace} />
              </span>
            ) : null}
            <ReplaceSafe note={note} onReplace={onReplace} />
          </li>
        ))}
      </ul>
    </div>
  );
}

/** What happens on the console after the files are on the card, said before anything is written: nothing changes until the person runs Daybreak. */
export function FirmwareNext({ plan, afterwards = false, layout = null }: { plan: CarePlan; afterwards?: boolean; layout?: EmummcLayout }) {
  if (!plan.firmware) return null;
  if (plan.firmware.route === "emummc") {
    return (
      <div className="care-firmware" data-after={afterwards ? "true" : undefined}>
        <h3>{t("care.review.emummc.title")}</h3>
        <p>{afterwards ? t(layout === "files" ? "care.done.emummc.next.files" : "care.done.emummc.next") : t(layout === "files" ? "care.review.emummc.intro.files" : "care.review.emummc.intro")}</p>
        {afterwards ? null : (
          <Disclosure label={t("care.review.firmware.checks.label")}>
            <p className="job-note">{t("care.review.firmware.checks")}</p>
          </Disclosure>
        )}
        {afterwards ? null : <BackupFirstNotice cardRef={plan.card} />}
      </div>
    );
  }
  return (
    <div className="care-firmware" data-after={afterwards ? "true" : undefined}>
      <h3>{t("care.review.firmware.title")}</h3>
      <p>{afterwards ? t("care.done.firmware.next") : t("care.review.firmware.intro")}</p>
      <ol className="care-firmware-steps">
        {FIRMWARE_STEPS.map((key) => (
          <li key={key}>{t(key)}</li>
        ))}
      </ol>
      {afterwards ? null : <p className="job-note">{t("care.review.firmware.checks")}</p>}
    </div>
  );
}

export const FIRMWARE_STEPS = ["care.review.firmware.step1", "care.review.firmware.step2", "care.review.firmware.step3", "care.review.firmware.step4", "care.review.firmware.step5", "care.review.firmware.step6"] as const;

export function CareReview({ plan, confirmLabel, onConfirm, onBack, onApproveEmpty, onReplace, choose, layout = null }: { plan: CarePlan; confirmLabel: string; onConfirm: () => void; onBack: () => void; /** "Use the newest build" for an app whose version cannot be proven: the plan is made again with it chosen. */ onReplace?: (id: string) => void; /** The person approves emptying the firmware folder: the plan is made again with that approval. */ onApproveEmpty?: () => void; /** The checklist: what is ticked, and what a tick does. Without it the steps are listed as they always were. */ choose?: ChoiceControls; /** How the card keeps its emuMMC, so the words say "files" when they are files. */ layout?: EmummcLayout }) {
  const blocked = plan.refusals.length > 0;
  const nothing = !plan.executable && !blocked;
  const busy = choose?.state.busy === true;
  const nothingTicked = choose !== undefined && choose.state.selection.length === 0;
  // With a checklist the button stays where it is and says why it cannot be pressed; without one there is nothing to confirm and no button.
  const why = busy ? null : nothingTicked ? t("care.choose.nothingTicked") : choose && nothing ? t("care.choose.nothingToDo") : choose && blocked ? t("care.choose.blocked") : null;
  const themes = plan.sentence.themes_switched_off;
  const identical = plan.left_out.filter((n) => n.code === "files_identical");
  const unproven = plan.steps.some((s) => s.proof === "none");
  // A thing that is behind but cannot be updated is shown once, in "Not updated" (with a checklist); the plain list below has the other findings only.
  const shownAbove = new Set(choose ? notUpdatedChoices(plan, choose).map((c) => c.id) : []);
  const needsApproval = plan.left_out.some((n) => n.code === "firmware_folder_not_empty");
  const tidyPlan = isTidyPlan(plan);
  // A tidy-up takes things off like a removal (no downloads, no space check) but is a quiet, safe clean-up: its button is the usual one.
  const removal = isRemovalOnly(plan) && !tidyPlan;
  const quiet = removal || tidyPlan;
  return (
    <section className="plan-review care-review" aria-labelledby="care-review-headline" data-busy={busy ? "true" : undefined}>
      <p className="plan-eyebrow">
        <StatusPill tone="neutral" icon={<Eye size={14} strokeWidth={2.5} aria-hidden="true" />}>
          {t("plan.eyebrow")}
        </StatusPill>
        <span>{t("plan.eyebrow.note")}</span>
      </p>
      <h2 className="plan-headline" id="care-review-headline">
        {nothingTicked ? t("care.choose.nothing.headline") : reviewSentence(plan, layout)}
      </h2>
      {plan.left_out.some((n) => n.code === "keys_missing") || plan.refusals.some((n) => n.code === "keys_missing") ? (
        <p className="care-review-themes" data-tone="warn">
          {t("care.review.keysLeft")}
        </p>
      ) : null}
      {themes > 0 && !(choose && plan.steps.some((s) => s.kind === "cleanup")) ? (
        <p className="care-review-themes" data-tone="warn">
          {t(plan.sentence.themes_because === "system_software" ? "care.review.themes.system" : "care.review.themes", { count: themes })}
        </p>
      ) : null}
      {choose ? <CareChoices plan={plan} controls={choose} layout={layout} /> : null}
      {plan.steps.length > 0 ? (
        choose ? (
          <Disclosure label={t("care.review.order", { count: plan.steps.length })}>
            <StepList steps={plan.steps} details={false} layout={layout} />
          </Disclosure>
        ) : (
          <div className="care-review-steps">
            <h3>{t("care.review.steps")}</h3>
            <StepList steps={plan.steps} details layout={layout} />
          </div>
        )
      ) : null}
      {plan.firmware ? <FirmwareNext plan={plan} layout={layout} /> : null}
      {!nothing && !quiet ? <SpaceCheckBar check={spaceOf(plan)} /> : null}
      {plan.space.estimate && !nothing && !quiet ? <p className="job-note">{t("care.review.estimate")}</p> : null}
      <Notes title={t("care.review.blocked")} notes={plan.refusals} tone="danger" />
      {identical.length > 0 ? (
        <p className="job-note care-identical">
          {t("care.review.identical", { count: identical.length, names: identical.map((n) => n.name ?? n.item ?? "").join(", ") })}
        </p>
      ) : null}
      {choose ? <NotUpdated plan={plan} controls={choose} /> : null}
      <Notes title={t("care.review.leftOut")} notes={plan.left_out.filter((n) => !QUIET.has(n.code) && !shownAbove.has(n.item ?? ""))} tone="warn" onReplace={choose?.onReplace ?? onReplace} busy={busy} />
      <Notes title={t("care.review.warnings")} notes={plan.warnings} tone="calm" />
      {!blocked && !nothing && !nothingTicked ? (
        <>
          <div className="plan-reassure">
            <ShieldCheck size={18} aria-hidden="true" />
            <div>
              <p>
                {t(tidyPlan ? "care.review.keep.tidy" : removal ? "care.review.keep.remove" : "care.review.keep")} {t("care.review.undo")}
              </p>
              {plan.kept.left_alone > 0 ? <p className="job-note">{t("care.review.leftAlone", { count: plan.kept.left_alone })}</p> : null}
              <p className="job-note">{t("care.review.games")}</p>
            </div>
          </div>
        </>
      ) : null}
      {plan.downloads.length > 0 ? (
        <Disclosure label={t("care.review.downloads")}>
          <ul className="care-downloads">
            {plan.downloads.map((d) => (
              <li key={`${d.item}-${d.name}`}>
                <span className="care-name">{d.name}</span> {t("care.review.from", { host: d.host })}
                {d.bytes !== null ? ` · ${formatBytes(d.bytes)}` : ""} · {t(`care.review.proof.${d.proof}` as "care.review.proof.sha256")}
              </li>
            ))}
          </ul>
        </Disclosure>
      ) : null}
      {unproven && !blocked ? <p className="job-note">{t("care.review.proof.none")}</p> : null}
      <div className="wizard-footer">
        <Button size="lg" onClick={onBack}>
          {t("plan.back")}
        </Button>
        {nothing && needsApproval && onApproveEmpty ? (
          <Button variant="primary" size="lg" onClick={onApproveEmpty}>
            {t("care.review.firmware.approveEmpty")}
          </Button>
        ) : null}
        {nothing && !choose ? null : (
          <Button variant={removal ? "danger" : "primary"} size="lg" icon={removal ? <Trash2 size={18} aria-hidden="true" /> : <CheckCircle2 size={18} aria-hidden="true" />} onClick={onConfirm} disabled={blocked || busy || nothingTicked || (choose !== undefined && nothing)} aria-describedby={why ? "care-confirm-why" : undefined}>
            {confirmLabel}
          </Button>
        )}
      </div>
      {why ? (
        <p className="job-note care-confirm-why" id="care-confirm-why">
          {why}
        </p>
      ) : null}
    </section>
  );
}
