// ./src/views/games/CloneFinish.tsx
/**
 * The last two steps of the Clone card flow and the summary beside them. Review says before: what would be read, what would be erased, what would be copied
 * and left out, and whether it fits. Result says after, and tells the truth: this version only plans, so nothing was written to either card, and the plan
 * number is the proof of what was planned. The rail on a wide window keeps the choices in sight from the first step. Nothing here writes a card.
 */
import { CheckCircle2, Info } from "lucide-react";
import { t } from "../../i18n";
import { formatBytes } from "../../api/format";
import type { ClonePlan } from "../../api/types";
import { activeLayout, copyBytes } from "./cloneState";
import type { CloneChoices } from "./cloneState";

export interface CloneNames {
  source: string;
  /** The card (its name) or the size (for example "256 GB") the clone goes to; empty until chosen. */
  dest: string;
  toCard: boolean;
}

export function ReviewStep({ plan, choices, names }: { plan: ClonePlan; choices: CloneChoices; names: CloneNames }) {
  const layout = activeLayout(plan, choices);
  const carry = plan.categories
    .filter((c) => c.selected && c.present)
    .map((c) => `${c.label} (${formatBytes(c.selectedBytes > 0 ? c.selectedBytes : c.bytes)})`)
    .join(", ");
  const left = (layout?.doesNotCarry ?? []).filter((x) => !x.startsWith("The console's own internal storage"));
  return (
    <section className="clone-step" aria-labelledby="clone-step-title">
      <h2 id="clone-step-title">{t("clone.step.review")}</h2>
      <p className="clone-line">{t("clone.review.line")}</p>
      <p className="clone-notice" role="note">
        <Info size={16} aria-hidden="true" /> {t("clone.next.body")}
      </p>
      <ol className="clone-steps" aria-label={t("clone.next.list")}>
        <li>{t("clone.next.from", { source: names.source })}</li>
        <li>{names.toCard ? t("clone.next.toCard", { dest: names.dest, layout: layout?.label ?? "" }) : t("clone.next.toSize", { size: names.dest, layout: layout?.label ?? "" })}</li>
        <li>{t("clone.next.carry", { list: carry })}</li>
        {left.length > 0 ? <li>{t("clone.next.leave", { list: left.join("; ") })}</li> : null}
        {layout && layout.fit.freeBytes !== null ? <li>{t("clone.next.space", { needed: formatBytes(layout.fit.neededBytes), free: formatBytes(layout.fit.freeBytes) })}</li> : null}
        <li>{t("clone.next.check")}</li>
      </ol>
    </section>
  );
}

export function ResultStep({ plan, names }: { plan: ClonePlan; names: CloneNames }) {
  return (
    <section className="clone-step" aria-labelledby="clone-step-title">
      <h2 id="clone-step-title">{t("clone.next.title")}</h2>
      <ul className="clone-result" aria-label={t("clone.step.result")}>
        <li>
          <CheckCircle2 size={16} aria-hidden="true" /> {t("clone.result.source", { source: names.source })}
        </li>
        <li>
          <CheckCircle2 size={16} aria-hidden="true" /> {names.toCard ? t("clone.result.dest", { dest: names.dest }) : t("clone.result.size", { size: names.dest })}
        </li>
        <li>
          <Info size={16} aria-hidden="true" /> {t("clone.result.size.would", { size: formatBytes(copyBytes(plan)) })}
        </li>
      </ul>
      <p className="clone-line">{t("clone.result.later")}</p>
      <p className="clone-facts num">{t("clone.next.hash", { hash: plan.planHash })}</p>
    </section>
  );
}

/** The choices so far, in one place beside the step (a wide window); a dash for what is not chosen yet. */
export function CloneRail({ plan, choices, names }: { plan: ClonePlan | null; choices: CloneChoices; names: CloneNames }) {
  const layout = plan ? activeLayout(plan, choices) : undefined;
  const dash = t("clone.rail.none");
  const fit = layout && layout.fit.fits !== null && layout.fit.freeBytes !== null ? (layout.fit.fits ? t("clone.layout.fits", { size: formatBytes(Math.max(0, layout.fit.freeBytes - layout.fit.neededBytes)) }) : t("clone.layout.over", { size: formatBytes(layout.fit.neededBytes - layout.fit.freeBytes) })) : dash;
  const rows: Array<[string, string]> = [
    [t("clone.rail.from"), names.source || dash],
    [t("clone.rail.to"), names.dest ? (names.toCard ? t("clone.rail.erased", { name: names.dest }) : names.dest) : dash],
    [t("clone.rail.copy"), plan && layout ? formatBytes(copyBytes(plan)) : dash],
    [t("clone.rail.setup"), layout?.label ?? dash],
    [t("clone.rail.space"), fit],
  ];
  return (
    <aside className="clone-rail" aria-label={t("clone.rail.title")}>
      <h2>{t("clone.rail.title")}</h2>
      <dl>
        {rows.map(([name, value]) => (
          <div key={name}>
            <dt>{name}</dt>
            <dd>{value}</dd>
          </div>
        ))}
      </dl>
    </aside>
  );
}
