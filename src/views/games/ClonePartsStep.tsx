// ./src/views/games/ClonePartsStep.tsx
/**
 * The "What to copy" step of the Clone card flow: a ruled row for each kind of content that is on the card (tick, size, one plain sentence, what is inside), how
 * the new card is set up (the engine's three layouts, the suggested one already picked), whether it fits and the one-click ways to leave something out. A
 * plan that is not executable keeps the next step closed and says why. Read-only: everything here is the plan.
 */
import { t } from "../../i18n";
import type { CloneCategory, CloneDeselect, ClonePlan } from "../../api/types";
import { LoadingPanel, SpaceCheckBar } from "../../components/kit";
import { CategoryTile, LayoutChoice, LeaveOutButtons } from "./CloneParts";
import { activeLayout, applyDeselect, overBy, reasonExtra, spaceCheckOf, suggestionsFor, tileState, toggleCategory, toggleFolder, toggleGame } from "./cloneState";
import type { CloneChoices } from "./cloneState";

export function PartsStep({ plan, choices, stale, edit }: { plan: ClonePlan | null; choices: CloneChoices; stale: boolean; edit: (change: (c: CloneChoices) => CloneChoices) => void }) {
  if (!plan) {
    return (
      <section className="clone-step" aria-labelledby="clone-step-title">
        <h2 id="clone-step-title">{t("clone.step.parts")}</h2>
        <LoadingPanel scene="card" size="sm" topic="plan" />
      </section>
    );
  }
  const layout = activeLayout(plan, choices);
  const space = spaceCheckOf(layout);
  const over = overBy(layout);
  const suggestions = over > 0 ? suggestionsFor(plan, layout) : [];
  const needsText = (names: string) => t("clone.tile.needs", { names });
  const warnings = [...new Set([...(layout?.warnings ?? []), ...plan.warnings, ...plan.notes])];
  // The engine's refusals in its own plain words, except the two the screen already says by itself (nothing chosen yet; the space).
  const refusals = plan.refusals.filter((r) => r.code !== "does_not_fit" && r.code !== "no_destination" && r.code !== "no_layout");
  return (
    <section className="clone-step" aria-labelledby="clone-step-title" aria-busy={stale}>
      <h2 id="clone-step-title">{t("clone.step.parts")}</h2>
      <p className="clone-line">{t("clone.parts.subtitle")}</p>
      <ul className="clone-tiles">
        {plan.categories
          .filter((c) => c.present)
          .map((cat: CloneCategory) => (
            <CategoryTile key={cat.id} cat={cat} state={tileState(cat, plan, choices, needsText)} choices={choices} onToggle={() => edit((c) => toggleCategory(c, cat))} onFolder={(path) => edit((c) => toggleFolder(c, path))} onGame={(id) => edit((c) => toggleGame(c, id))} />
          ))}
      </ul>

      <h3 id="clone-layout-h" className="clone-sub">
        {t("clone.layout.title")}
      </h3>
      <div className="clone-layouts" role="radiogroup" aria-labelledby="clone-layout-h">
        {plan.layouts.map((l) => (
          <LayoutChoice key={l.id} layout={l} selected={choices.layout === l.id} hasEmummc={plan.source.hasEmummc} onPick={() => edit((c) => ({ ...c, layout: l.id }))} />
        ))}
      </div>

      {space ? (
        <SpaceCheckBar check={space} variant="clone">
          {over > 0 ? (
            <>
              {reasonExtra(layout?.fit.reason ?? null) ? <p className="clone-reason">{reasonExtra(layout?.fit.reason ?? null)}</p> : null}
              {suggestions.length > 0 ? <LeaveOutButtons suggestions={suggestions} onLeaveOut={(d: CloneDeselect) => edit((c) => applyDeselect(c, d))} /> : <p className="clone-facts">{t("clone.deselect.none")}</p>}
            </>
          ) : null}
        </SpaceCheckBar>
      ) : (
        <p className="clone-facts">{stale ? t("clone.space.checking") : t("clone.space.pickDest")}</p>
      )}
      {refusals.length > 0 ? (
        <div className="plan-notes" data-tone="danger" role="alert">
          <h3>{t("clone.refusals.title")}</h3>
          <ul>
            {refusals.map((r) => (
              <li key={r.code + r.message}>{r.message}</li>
            ))}
          </ul>
        </div>
      ) : null}
      {warnings.length > 0 ? (
        <div className="plan-notes" data-tone="warn">
          <h3>{t("clone.warnings.title")}</h3>
          <ul>
            {warnings.map((w) => (
              <li key={w}>{w}</li>
            ))}
          </ul>
        </div>
      ) : null}
    </section>
  );
}
