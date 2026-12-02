// ./src/views/care/CareReview.tsx
/**
 * "Say before": what making a card current will do, in one sentence and a short list, before anything is written. The sentence comes from the
 * engine's numbers (what is updated or added, how big, which Home Menu themes are switched off first and why), then the steps in the real order
 * with where each file comes from, the space check, what was left out and why (the engine's own three parts), what is kept, and that Undo is
 * available. One primary button confirms; nothing happens until it is pressed.
 */
import { CheckCircle2, Eye, ShieldCheck } from "lucide-react";
import { t } from "../../i18n";
import { formatBytes } from "../../api/format";
import type { CarePlan, CarePlanNote, CarePlanStep } from "../../api/careTypes";
import type { SpaceCheck } from "../../api/types";
import { Button, Disclosure, SpaceCheckBar, StatusPill } from "../../components/kit";
import { versionText } from "./careModel";

/** The engine's space guess in the shape the shared space bar takes. */
export function spaceOf(plan: CarePlan): SpaceCheck {
  return { storage: "card", neededBytes: plan.space.needed_bytes, freeBytes: plan.space.free_bytes, overByBytes: plan.space.over_by_bytes, fits: plan.space.fits, suggestions: [] };
}

/** The first sentence: what is updated, what is added, how big. */
export function reviewSentence(plan: CarePlan): string {
  const { updates, adds, bytes, system } = plan.sentence;
  const parts: string[] = [];
  if (updates > 0) parts.push(t("care.review.part.updates", { count: updates }));
  if (adds > 0) parts.push(t("care.review.part.adds", { count: adds }));
  if (system) parts.push(t(plan.firmware?.route === "emummc" ? "care.review.part.systemEmummc" : "care.review.part.system", { version: system }));
  if (parts.length === 0) return t("care.review.nothing");
  return t("care.review.sentence", { what: parts.join(` ${t("common.and")} `), size: formatBytes(bytes) });
}

/**
 * The confirm button names what it will do and how many things: "Update 3 things", "Add 2 things", "Apply 4 changes". A single named thing ("Update sys-patch")
 * and the system software (its own sentence) keep the label they were opened with.
 */
export function confirmWords(plan: CarePlan, label: string): string {
  if (label !== t("care.action.makeCurrent") || plan.sentence.system || plan.firmware) return label;
  const { updates, adds } = plan.sentence;
  const count = updates + adds;
  if (count <= 0) return label;
  return t(adds === 0 ? "care.confirm.update" : updates === 0 ? "care.confirm.add" : "care.confirm.apply", { count });
}

/** Findings that are good news or nothing to act on: they are not listed as "left out". */
const QUIET = new Set(["already_current", "nothing_to_do", "not_newer", "files_identical", "already_placed"]);

function stepLine(step: CarePlanStep): { title: string; sub: string; size: string } {
  if (step.kind === "cleanup") return { title: t("care.review.step.themes", { count: step.themes.length }), sub: t("care.review.step.themes.note"), size: "" };
  if (step.kind === "system" && step.action === "emummc_update") {
    const where = step.origin ? t("care.review.from", { host: step.origin.host }) : "";
    return { title: t("care.review.step.system.emummc", { version: step.to ?? "" }), sub: [t("care.review.step.system.emummc.sub"), where].filter(Boolean).join(" · "), size: step.bytes !== null ? formatBytes(step.bytes) : "" };
  }
  if (step.kind === "system" && step.action === "place") {
    const where = step.origin ? t("care.review.from", { host: step.origin.host }) : "";
    return { title: t("care.review.step.system.place", { version: step.to ?? "" }), sub: [t("care.review.step.system.place.sub"), where].filter(Boolean).join(" · "), size: step.bytes !== null ? formatBytes(step.bytes) : "" };
  }
  if (step.kind === "system") return { title: t("care.review.step.system", { from: step.from ?? "", to: step.to ?? "" }), sub: t("care.review.step.system.note"), size: "" };
  const version = versionText(step.from, step.to, step.action === "update");
  const where = step.origin ? t("care.review.from", { host: step.origin.host }) : "";
  return { title: step.name, sub: [version, where].filter(Boolean).join(" · "), size: step.bytes !== null ? formatBytes(step.bytes) : "" };
}

function Notes({ title, notes, tone }: { title: string; notes: CarePlanNote[]; tone: "danger" | "warn" | "calm" }) {
  if (notes.length === 0) return null;
  return (
    <div className="plan-notes" data-tone={tone} role={tone === "danger" ? "alert" : undefined}>
      <h3>{title}</h3>
      <ul>
        {notes.map((note) => (
          <li key={`${note.code}-${note.item ?? ""}`}>
            <span className="care-note-what">{note.what_happened}</span> <span className="care-note-todo">{note.what_to_do}</span>
          </li>
        ))}
      </ul>
    </div>
  );
}

/** What happens on the console after the files are on the card, said before anything is written: nothing changes until the person runs Daybreak. */
export function FirmwareNext({ plan, afterwards = false }: { plan: CarePlan; afterwards?: boolean }) {
  if (!plan.firmware) return null;
  if (plan.firmware.route === "emummc") {
    return (
      <div className="care-firmware" data-after={afterwards ? "true" : undefined}>
        <h3>{t("care.review.emummc.title")}</h3>
        <p>{afterwards ? t("care.done.emummc.next") : t("care.review.emummc.intro")}</p>
        {afterwards ? null : <p className="job-note">{t("care.review.firmware.checks")}</p>}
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

export function CareReview({ plan, confirmLabel, onConfirm, onBack, onApproveEmpty }: { plan: CarePlan; confirmLabel: string; onConfirm: () => void; onBack: () => void; /** The person approves emptying the firmware folder: the plan is made again with that approval. */ onApproveEmpty?: () => void }) {
  const blocked = plan.refusals.length > 0;
  const nothing = !plan.executable && !blocked;
  const themes = plan.sentence.themes_switched_off;
  const identical = plan.left_out.filter((n) => n.code === "files_identical");
  const unproven = plan.steps.some((s) => s.proof === "none");
  const needsApproval = plan.left_out.some((n) => n.code === "firmware_folder_not_empty");
  return (
    <section className="plan-review care-review" aria-labelledby="care-review-headline">
      <p className="plan-eyebrow">
        <StatusPill tone="neutral" icon={<Eye size={14} strokeWidth={2.5} aria-hidden="true" />}>
          {t("plan.eyebrow")}
        </StatusPill>
        <span>{t("plan.eyebrow.note")}</span>
      </p>
      <h2 className="plan-headline" id="care-review-headline">
        {reviewSentence(plan)}
      </h2>
      {plan.left_out.some((n) => n.code === "keys_missing") || plan.refusals.some((n) => n.code === "keys_missing") ? (
        <p className="care-review-themes" data-tone="warn">
          {t("care.review.keysLeft")}
        </p>
      ) : null}
      {themes > 0 ? (
        <p className="care-review-themes" data-tone="warn">
          {t(plan.sentence.themes_because === "system_software" ? "care.review.themes.system" : "care.review.themes", { count: themes })}
        </p>
      ) : null}
      {plan.steps.length > 0 ? (
        <div className="care-review-steps">
          <h3>{t("care.review.steps")}</h3>
          <ol className="care-steps">
            {plan.steps.map((step) => {
              const line = stepLine(step);
              return (
                <li key={step.id} className="care-step" data-kind={step.kind} data-action={step.action}>
                  <span className="care-step-main">
                    <span className="care-step-name">{line.title}</span>
                    <span className="care-step-sub">{line.sub}</span>
                    {step.kind === "cleanup" && step.themes.some((theme) => theme.name) ? <span className="care-step-sub">{step.themes.map((theme) => theme.name).filter(Boolean).join(", ")}</span> : null}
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
                      </Disclosure>
                    ) : null}
                  </span>
                  <span className="care-step-size num">{line.size}</span>
                </li>
              );
            })}
          </ol>
        </div>
      ) : null}
      {plan.firmware ? <FirmwareNext plan={plan} /> : null}
      {!nothing ? <SpaceCheckBar check={spaceOf(plan)} /> : null}
      {plan.space.estimate && !nothing ? <p className="job-note">{t("care.review.estimate")}</p> : null}
      <Notes title={t("care.review.blocked")} notes={plan.refusals} tone="danger" />
      {identical.length > 0 ? (
        <p className="job-note care-identical">
          {t("care.review.identical", { count: identical.length, names: identical.map((n) => n.name ?? n.item ?? "").join(", ") })}
        </p>
      ) : null}
      <Notes title={t("care.review.leftOut")} notes={plan.left_out.filter((n) => !QUIET.has(n.code))} tone="warn" />
      <Notes title={t("care.review.warnings")} notes={plan.warnings} tone="calm" />
      {!blocked && !nothing ? (
        <>
          <p className="plan-reassure">
            <ShieldCheck size={18} aria-hidden="true" /> {t("care.review.keep")} {t("care.review.undo")}
          </p>
          {plan.kept.left_alone > 0 ? <p className="job-note">{t("care.review.leftAlone", { count: plan.kept.left_alone })}</p> : null}
          <p className="job-note">{t("care.review.games")}</p>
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
        {nothing ? null : (
          <Button variant="primary" size="lg" icon={<CheckCircle2 size={18} aria-hidden="true" />} onClick={onConfirm} disabled={blocked}>
            {confirmLabel}
          </Button>
        )}
      </div>
    </section>
  );
}
