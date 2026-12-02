// ./src/views/games/CloneView.tsx
/**
 * Clone to a new SD: pick the card to copy from and where the clone goes, tick what to copy, choose how the new card is set up and see at
 * once whether it fits. The Clone button stays grey until the plan can be carried out; pressing it only shows what it will do (the step that
 * writes a card is not built yet). Everything on this screen is a read-only plan.
 */
import { useEffect, useId, useMemo, useRef, useState } from "react";
import { Layers, ShieldCheck } from "lucide-react";
import { t } from "../../i18n";
import { formatBytes } from "../../api/format";
import type { CloneCategory, CloneDeselect, ClonePlan } from "../../api/types";
import { Button, EmptyState, ErrorPanel, LiveLoader, ScreenHead, SpaceCheckBar, Stepper, useSnapshotOf } from "../../components/kit";
import { useGames } from "./GamesContext";
import { CategoryTile, CloneSummary, LayoutChoice, LeaveOutButtons } from "./CloneParts";
import {
  activeLayout,
  applyDeselect,
  reasonExtra,
  buildCloneRequest,
  cloneButton,
  cloneDestination,
  cloneDestinationCards,
  cloneSourceCards,
  initialChoices,
  overBy,
  spaceCheckOf,
  suggestionsFor,
  tileState,
  toggleCategory,
  toggleFolder,
  toggleGame,
} from "./cloneState";
import type { ButtonReason, CloneChoices } from "./cloneState";
import { useClonePlan } from "./useClonePlan";

const PRESETS_GB = [64, 128, 256, 512, 1000];
/** Where the person is on the way to a clone, as a progress rail: the card to copy, where to, what to copy, then the check. */
const CLONE_STEPS = ["from", "to", "parts", "check"] as const;

function sourceFacts(plan: ClonePlan): string {
  const s = plan.source;
  const parts = [t("clone.source.facts", { used: formatBytes(s.usedBytes + (s.emummcBytes ?? 0)), size: formatBytes(s.sizeBytes ?? 0) })];
  parts.push(t(s.hasEmummc ? (s.emummcKind === "partition" ? "clone.source.emummc.partition" : s.emummcKind === "file" ? "clone.source.emummc.file" : "clone.source.emummc.unknown") : "clone.source.emummc.none"));
  if (s.systemSoftware) parts.push(t("clone.source.system", { version: s.systemSoftware }));
  return parts.join(" ");
}

export function CloneView({ debounceMs }: { debounceMs?: number } = {}) {
  const { cards, card } = useGames();
  const [choices, setChoices] = useState<CloneChoices>(() => initialChoices(cards, card));
  const [summaryOpen, setSummaryOpen] = useState(false);
  // The request needs the categories of the last plan (to say which ones to keep once a tick was changed).
  const lastPlan = useRef<ClonePlan | null>(null);
  const request = useMemo(() => buildCloneRequest(choices, lastPlan.current), [choices]);
  const { plan, error, loading, stale, progress, retry, cancel } = useClonePlan(request, debounceMs);
  const readSnapshot = useSnapshotOf(progress);
  lastPlan.current = plan;

  const sources = cloneSourceCards(cards);
  const destinations = cloneDestinationCards(cards, choices.source);
  const sourceCard = cards.find((c) => c.id === choices.source) ?? null;
  const ids = { source: useId(), card: useId(), size: useId(), mode: useId() };

  // The layout we suggest is ticked for the person once the first plan arrives; they can pick another one.
  const picked = useRef<string | null>(null);
  useEffect(() => {
    if (!plan || choices.layout || picked.current === choices.source) return;
    const suggested = plan.layouts.find((l) => l.recommended && l.available);
    if (suggested) {
      picked.current = choices.source;
      setChoices((c) => (c.layout ? c : { ...c, layout: suggested.id }));
    }
  }, [plan, choices.layout, choices.source]);

  // Cards that show up after the screen opened (or came back): start from the usual choices.
  useEffect(() => {
    if (choices.source === null && cloneSourceCards(cards).length > 0) setChoices(initialChoices(cards, card));
  }, [cards, card, choices.source]);

  if (sources.length === 0) {
    return (
      <div className="view care-view clone-view">
        <ScreenHead title={t("clone.title")} subtitle={t("clone.subtitle")} />
        <EmptyState icon={<Layers size={36} strokeWidth={1.5} />} title={t("clone.source.none")} />
      </div>
    );
  }

  // Every change is made on the latest choices (never on the ones a handler saw when it was drawn), so two quick changes cannot undo each other.
  const edit = (change: (c: CloneChoices) => CloneChoices) => setChoices(change);
  const pickSource = (id: string) => {
    const dests = cloneDestinationCards(cards, id);
    edit((c) => ({ ...c, source: id, layout: null, overrides: {}, skipGames: [], skipFolders: [], destCardId: dests.some((d) => d.id === c.destCardId) ? c.destCardId : (dests[0]?.id ?? null) }));
  };

  const layout = plan ? activeLayout(plan, choices) : undefined;
  const space = spaceCheckOf(layout);
  const over = overBy(layout);
  const button = cloneButton(plan, { stale, loading, failed: error !== null });
  const suggestions = plan && over > 0 ? suggestionsFor(plan, layout) : [];
  const leaveOut = (d: CloneDeselect) => edit((c) => applyDeselect(c, d));
  const destination = cloneDestination(choices);
  const destName = destination.kind === "card" ? (cards.find((c) => c.id === destination.cardId)?.label ?? "") : destination.kind === "size" ? formatBytes(destination.bytes) : "";
  const reasonText: Record<ButtonReason, string> = {
    checking: t("clone.button.checking"),
    noDest: t("clone.button.noDest"),
    noLayout: t("clone.button.noLayout"),
    over: t("clone.button.over"),
    refused: t("clone.button.refused"),
    ready: t("clone.button.ready"),
    error: t("clone.button.error"),
  };
  // The engine's refusals in its own plain words, except the two the screen already says by itself (nothing chosen yet; the space).
  const refusals = plan ? plan.refusals.filter((r) => r.code !== "does_not_fit" && r.code !== "no_destination" && r.code !== "no_layout") : [];
  const warnings = plan ? [...new Set([...(layout?.warnings ?? []), ...plan.warnings])] : [];
  const mainRefusal = error !== null && (error.kind === "clone_main_card" || error.kind === "clone_same_card");
  const visibleCategories = plan ? plan.categories.filter((c) => c.present) : [];
  const needsText = (names: string) => t("clone.tile.needs", { names });
  const reasonId = "clone-button-reason";
  const cloneStep: (typeof CLONE_STEPS)[number] = !plan || destination.kind === "none" ? (choices.source ? "to" : "from") : choices.layout ? "check" : "parts";

  return (
    <div className="view care-view clone-view">
      <ScreenHead title={t("clone.title")} subtitle={t("clone.subtitle")} />
      <div className="clone-column">
        <Stepper label={t("clone.steps.label")} current={cloneStep} steps={CLONE_STEPS.map((id) => ({ id, label: t(`clone.step.${id}` as const) }))} />
        <p className="plan-reassure">
          <ShieldCheck size={18} aria-hidden="true" /> {t("clone.reassure")}
        </p>

        <section className="section clone-step" aria-labelledby={`${ids.source}-h`}>
          <h2 id={`${ids.source}-h`}>{t("clone.source.title")}</h2>
          <div className="clone-field">
            <label htmlFor={ids.source}>{t("clone.source.label")}</label>
            <select id={ids.source} value={choices.source ?? ""} onChange={(e) => pickSource(e.target.value)}>
              {sources.map((c) => (
                <option key={c.id} value={c.id}>
                  {c.label} · {formatBytes(c.sizeBytes)}
                  {c.reason === "main" ? ` (${t("clone.source.main")})` : ""}
                </option>
              ))}
            </select>
          </div>
          <p className="drawer-note">{plan && !stale ? sourceFacts(plan) : t("clone.source.hint")}</p>
        </section>

        <section className="section clone-step" aria-labelledby={`${ids.mode}-h`}>
          <h2 id={`${ids.mode}-h`}>{t("clone.dest.title")}</h2>
          <div className="segmented" role="group" aria-label={t("clone.dest.mode")}>
            <button type="button" aria-pressed={choices.destMode === "card"} onClick={() => edit((c) => ({ ...c, destMode: "card" }))}>
              {t("clone.dest.mode.card")}
            </button>
            <button type="button" aria-pressed={choices.destMode === "size"} onClick={() => edit((c) => ({ ...c, destMode: "size" }))}>
              {t("clone.dest.mode.size")}
            </button>
          </div>
          {choices.destMode === "card" ? (
            destinations.length === 0 ? (
              <p>{t("clone.dest.card.none")}</p>
            ) : (
              <div className="clone-field">
                <label htmlFor={ids.card}>{t("clone.dest.card.label")}</label>
                <select id={ids.card} value={choices.destCardId ?? ""} onChange={(e) => edit((c) => ({ ...c, destCardId: e.target.value || null }))}>
                  <option value="">{t("clone.dest.card.choose")}</option>
                  {destinations.map((c) => (
                    <option key={c.id} value={c.id}>
                      {c.label} · {formatBytes(c.sizeBytes)}
                    </option>
                  ))}
                </select>
                <p className="drawer-note">{t("clone.dest.card.erase")}</p>
              </div>
            )
          ) : (
            <div className="clone-field">
              <label htmlFor={ids.size}>{t("clone.dest.size.label")}</label>
              <input id={ids.size} type="number" inputMode="numeric" min={1} max={2000} step={1} value={choices.destGb ?? ""} aria-invalid={destination.kind === "none"} aria-describedby={`${ids.size}-hint`} onChange={(e) => edit((c) => ({ ...c, destGb: e.target.value === "" ? null : Number(e.target.value) }))} />
              <div className="segmented" role="group" aria-label={t("clone.dest.size.group")}>
                {PRESETS_GB.map((gb) => (
                  <button key={gb} type="button" aria-pressed={choices.destGb === gb} onClick={() => edit((c) => ({ ...c, destGb: gb }))}>
                    {t("clone.dest.size.preset", { gb })}
                  </button>
                ))}
              </div>
              <p className="drawer-note" id={`${ids.size}-hint`}>
                {destination.kind === "none" ? t("clone.dest.size.invalid") : t("clone.dest.size.hint")}
              </p>
            </div>
          )}
        </section>

        {error ? (
          <>
            <ErrorPanel error={error} onRetry={retry} />
            {mainRefusal && error.detail ? <p className="clone-engine-says">{error.detail}</p> : null}
          </>
        ) : null}

        {!plan && !error ? (
          <section className="section">
            <LiveLoader
              scene="card"
              snapshot={readSnapshot.message ? readSnapshot : { ...readSnapshot, message: t("clone.progress.reading") }}
              title={t("loader.title.card")}
              note={t("clone.loading")}
              actions={
                <button type="button" className="btn-ghost" onClick={cancel}>
                  {t("clone.loading.stop")}
                </button>
              }
            />
          </section>
        ) : null}

        {plan ? (
          <>
            <section className="section clone-step" aria-labelledby="clone-parts-h" aria-busy={stale || loading}>
              <div className="section-head">
                <div>
                  <h2 id="clone-parts-h">{t("clone.parts.title")}</h2>
                  <p className="subtitle">{t("clone.parts.subtitle")}</p>
                </div>
              </div>
              <ul className="clone-tiles">
                {visibleCategories.map((cat: CloneCategory) => (
                  <CategoryTile key={cat.id} cat={cat} state={tileState(cat, plan, choices, needsText)} choices={choices} onToggle={() => edit((c) => toggleCategory(c, cat))} onFolder={(path) => edit((c) => toggleFolder(c, path))} onGame={(id) => edit((c) => toggleGame(c, id))} />
                ))}
              </ul>
            </section>

            <section className="section clone-step" aria-labelledby="clone-layout-h">
              <div className="section-head">
                <div>
                  <h2 id="clone-layout-h">{t("clone.layout.title")}</h2>
                  <p className="subtitle">{t("clone.layout.subtitle")}</p>
                </div>
              </div>
              <div className="clone-layouts" role="radiogroup" aria-labelledby="clone-layout-h">
                {plan.layouts.map((l) => (
                  <LayoutChoice key={l.id} layout={l} selected={choices.layout === l.id} hasEmummc={plan.source.hasEmummc} onPick={() => edit((c) => ({ ...c, layout: l.id }))} />
                ))}
              </div>
            </section>

            {warnings.length > 0 || plan.notes.length > 0 ? (
              <section className="plan-notes" data-tone="warn">
                <h3>{t("clone.warnings.title")}</h3>
                <ul>
                  {[...warnings, ...plan.notes].map((w) => (
                    <li key={w}>{w}</li>
                  ))}
                </ul>
              </section>
            ) : null}
          </>
        ) : null}

        {/* The bar is always there, so the greyed-out Clone button never disappears (also while the plan is read or when it failed). */}
        <div className="clone-footer" aria-busy={stale || loading}>
          <div className="clone-footer-info">
            {!plan ? (
              error ? null : <p className="drawer-note">{t("clone.space.checking")}</p>
            ) : space ? (
              <SpaceCheckBar check={space} variant="clone">
                {over > 0 ? (
                  <>
                    {reasonExtra(layout?.fit.reason ?? null) ? <p className="clone-reason">{reasonExtra(layout?.fit.reason ?? null)}</p> : null}
                    {suggestions.length > 0 ? <LeaveOutButtons suggestions={suggestions} onLeaveOut={leaveOut} /> : <p className="drawer-note">{t("clone.deselect.none")}</p>}
                  </>
                ) : null}
              </SpaceCheckBar>
            ) : (
              <p className="drawer-note">{loading || stale ? t("clone.space.checking") : t("clone.space.pickDest")}</p>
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
          </div>
          <div className="clone-actions">
            <p className="drawer-note" id={reasonId} aria-live="polite">
              {stale || loading ? t("clone.updating") : reasonText[button.reason]}
            </p>
            <Button variant="primary" size="lg" disabled={!button.enabled} aria-describedby={reasonId} onClick={() => setSummaryOpen(true)}>
              {t("clone.button")}
            </Button>
          </div>
        </div>
      </div>
      {summaryOpen && plan ? <CloneSummary plan={plan} choices={choices} sourceName={sourceCard?.label ?? ""} destName={destName} onClose={() => setSummaryOpen(false)} /> : null}
    </div>
  );
}
