// ./src/views/care/CareTidy.tsx
/**
 * The words of a tidy-up from Card health (the old signature patches, the empty folders on the memory card) inside the care change flow: what goes (the files, collapsed), and
 * what stays, said plainly before anything is written ("Your other patches, such as bluetooth_patches, stay."). The engine names the things and counts them; this only shows them.
 */
import { t } from "../../i18n";
import type { CarePlan, CarePlanStep } from "../../api/careTypes";
import { Disclosure } from "../../components/kit";
import { keptFolderNames, tidyCount } from "./careModel";

/** "Your other patches, such as bluetooth_patches, stay." with the names the engine lists as staying (the first three), or the same without names. */
export function keptSentence(step: CarePlanStep): string {
  if (step.id === "static_patches") {
    const names = keptFolderNames(step);
    return names.length > 0 ? t("care.review.tidy.kept.patches", { names: names.slice(0, 3).join(", ") }) : t("care.review.tidy.kept.patches.none");
  }
  return t("care.review.tidy.kept.folders");
}

/** What a tidy step takes off the card and what stays, folded under its row. */
export function TidyDetails({ step }: { step: CarePlanStep }) {
  const count = tidyCount(step);
  return (
    <>
      {step.why ? <span className="care-step-sub care-step-why">{step.why}</span> : null}
      {step.changes.length > 0 ? (
        <Disclosure label={t("care.review.tidy.files", { count })}>
          <ul className="care-files">
            {step.changes.map((change) => (
              <li key={change.path}>
                <span className="care-file-action">{t(`care.review.file.${change.action}` as "care.review.file.create")}</span> <span className="care-name">{change.path}</span>
              </li>
            ))}
            {count > step.changes.length ? <li>{t("care.review.files.more", { count: count - step.changes.length })}</li> : null}
          </ul>
        </Disclosure>
      ) : null}
      <span className="care-step-sub care-step-kept">{keptSentence(step)}</span>
    </>
  );
}

/** The one sentence about what the plan takes off, built from its steps ("the old signature patches and 25 empty folders"). */
export function tidyWhat(plan: CarePlan): string {
  return plan.steps.map((step) => (step.id === "static_patches" ? t("care.review.tidy.part.static_patches") : t("care.review.tidy.part.empty_folders", { count: tidyCount(step) }))).join(` ${t("common.and")} `);
}
