// ./src/views/games/RemoveFlow.tsx
/**
 * Removing games, one or many: a plan that names every game with what it frees, an optional "save a copy of
 * each game first (NSP)" with its own space check, a plain "You are about to delete ..., are you sure?"
 * confirmation (a danger button, the safe button has the focus), then the removal. Removing is final: there is
 * no Undo, which is why the copy and the confirmation exist.
 * Archived games (the console keeps an entry, the files are gone) are removed the same way, with their own
 * words: only the leftover entry goes, there is nothing to copy, saved progress and permission to play are kept.
 */
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { FolderOpen } from "lucide-react";
import { t } from "../../i18n";
import { formatBytes } from "../../api/format";
import { chooseFolder } from "../../api/folderPicker";
import { toUiError, useGamesApi } from "../../api/gamesApi";
import type { ExportCheck, Plan, RemoveItem, UiError } from "../../api/types";
import { ConfirmDialog, DoneBurst, Drawer, ErrorPanel, JobProgress, PlanReview, LoadingPanel, SpaceCheckBar, StepChecklist, isArchivedRemoval } from "../../components/kit";
import { useGames, useJob } from "./GamesContext";

const asSpace = (e: ExportCheck) => ({ storage: "console" as const, neededBytes: e.neededBytes, freeBytes: e.freeBytes, overByBytes: e.overByBytes, fits: e.fits, suggestions: [] });

/**
 * "Pokémon Quest, Stencil Art (update)": every game by name; a part of a game says which part. Several parts of one game are one entry
 * ("Quest Kart (12 extras)"), so a game with 99 extras does not make a 99-name sentence.
 */
export function nameList(plan: Plan): string {
  const entries: Array<{ name: string; whats: string[]; whole: boolean }> = [];
  for (const g of plan.removal?.games ?? []) {
    const whole = g.what === t("plan.what.everything");
    const existing = entries.find((e) => e.name === g.name && !e.whole && !whole);
    if (existing) existing.whats.push(g.what);
    else entries.push({ name: g.name, whats: [g.what], whole });
  }
  return entries.map((e) => (e.whole ? e.name : t("remove.namePart", { name: e.name, what: e.whats.length > 3 ? t("remove.parts.count", { count: e.whats.length }) : e.whats.join(", ") }))).join(", ");
}

/**
 * What a removal of only PARTS of games is called ("3 extras", "the update", "2 extras and the update"), or null when whole games go. The buttons and the
 * done screen use it so that taking out three extras never says "Remove 3 games" or "Removed Kart Kingdom".
 */
export function partsWords(plan: Plan): string | null {
  const lines = plan.removal?.games ?? [];
  if (lines.length === 0 || !lines.every((g) => g.partKind !== undefined)) return null;
  const count = (kind: "extra" | "update") => lines.filter((g) => g.partKind === kind).reduce((n, g) => n + (g.partCount ?? 1), 0);
  const extras = count("extra");
  const update = count("update");
  return [extras > 0 ? t("plan.parts.extras", { count: extras }) : "", update > 0 ? t("plan.parts.update") : ""].filter(Boolean).join(t("remove.parts.and"));
}

/** The confirmation lists the first lines and says how many more there are. */
const CONFIRM_LINES = 8;

export function RemoveFlow({ items: asked, names, leftover = false, onClose }: { items: RemoveItem[]; /** The games' names by id: with them, a removal of several can be ticked and unticked before it is confirmed. */ names?: Record<string, string>; /** The entries are the console's leftover entries of archived games (Card health): the checklist says only the entry goes, not "the game and everything of it". */ leftover?: boolean; onClose: () => void }) {
  const api = useGamesApi();
  const { card } = useGames();
  const job = useJob();
  const [exportFirst, setExportFirst] = useState(false);
  const [exportDir, setExportDir] = useState<string | undefined>(undefined);
  const [plan, setPlan] = useState<Plan | null>(null);
  const [planError, setPlanError] = useState<UiError | null>(null);
  const [confirming, setConfirming] = useState(false);
  // A removal of several is a checklist: a game that is unticked is left out of the plan (the plan is made again for the rest), nothing else changes.
  const [dropped, setDropped] = useState<ReadonlySet<number>>(new Set());
  const items = useMemo(() => asked.filter((_, index) => !dropped.has(index)), [asked, dropped]);
  const choosing = asked.length > 1 && names !== undefined && asked.every((item) => names[item.gameId] !== undefined);
  const run = useRef(0);

  const makePlan = useCallback(() => {
    if (!card) return;
    const mine = (run.current += 1);
    setPlanError(null);
    // Never leave an old plan on screen while a new one is made: it would not match the copy option.
    setPlan(null);
    if (items.length === 0) return;
    api.planRemoveMany(card.id, items, { exportFirst, exportDir }).then(
      (p) => mine === run.current && setPlan(p),
      (raw) => mine === run.current && setPlanError(toUiError(raw)),
    );
  }, [api, card, items, exportFirst, exportDir]);

  // The plan is made again whenever the copy option or its folder changes, so the space check is always current.
  useEffect(() => {
    makePlan();
  }, [makePlan]);

  const pickFolder = async () => {
    const dir = await chooseFolder();
    if (dir) setExportDir(dir);
  };

  const start = async () => {
    if (!card || !plan) return;
    setConfirming(false);
    await job.run((onProgress) => api.runPlan(card.id, plan.id, onProgress));
  };

  const retry = () => {
    const stale = job.error?.kind === "card_changed";
    job.reset();
    if (stale) {
      setPlan(null);
      makePlan();
    } else void start();
  };

  const gameNames = plan ? nameList(plan) : "";
  const parts = plan ? partsWords(plan) : null;
  const gamesCount = (plan?.removal?.games ?? []).length;
  const archivedOnly = plan !== null && isArchivedRemoval(plan);
  const needsFolder = exportFirst && !exportDir && !archivedOnly;
  const title = archivedOnly ? (asked.length === 1 ? t("remove.archived.one") : t("remove.archived.many", { count: items.length })) : asked.length === 1 ? t("remove.flow.one") : t("remove.flow.many", { count: asked.length });
  const idle = job.state === "idle";
  return (
    <Drawer label={title} onClose={onClose} locked={job.state === "running"}>
      {choosing && idle ? (
        <StepChecklist
          idPrefix="remove-choose"
          title={t("remove.choose.title")}
          hint={t("remove.choose.hint")}
          busy={!plan && !planError && items.length > 0}
          pickLabel={(name) => t("remove.choose.pick", { name })}
          rows={asked.map((item, index) => ({ id: String(index), name: names[item.gameId] ?? item.gameId, sub: item.parts === "everything" ? t(leftover ? "remove.choose.leftover" : "remove.choose.everything") : t("remove.choose.some"), checked: !dropped.has(index) }))}
          onToggle={(id) => setDropped((current) => { const next = new Set(current); if (next.has(Number(id))) next.delete(Number(id)); else next.add(Number(id)); return next; })}
        />
      ) : null}
      {choosing && idle && items.length === 0 ? <p className="job-note">{t("remove.choose.none")}</p> : null}
      {planError ? <ErrorPanel error={planError} onRetry={makePlan} /> : null}
      {!plan && !planError && items.length > 0 ? <LoadingPanel scene="card" size="sm" topic="plan" /> : null}
      {idle && !archivedOnly ? (
        <section className="export-box" aria-labelledby="export-title">
          <h3 id="export-title">{t("remove.export.title")}</h3>
          <label className="switch-row">
            <input type="checkbox" checked={exportFirst} onChange={(e) => setExportFirst(e.target.checked)} /> {t("remove.export.label")}
          </label>
          {exportFirst ? (
            <>
              <div className="wizard-footer">
                <button type="button" className="btn-secondary" onClick={() => void pickFolder()}>
                  <FolderOpen size={16} aria-hidden="true" /> {t("remove.export.choose")}
                </button>
                <span className="drawer-note">{exportDir ?? t("remove.export.none")}</span>
              </div>
              {plan?.removal?.export ? <SpaceCheckBar check={asSpace(plan.removal.export)} variant="export" /> : null}
            </>
          ) : (
            <p className="drawer-note">{t("remove.export.hint")}</p>
          )}
        </section>
      ) : null}
      {plan && idle ? <PlanReview plan={plan} confirmLabel={archivedOnly ? t("remove.archived.review") : parts ? t("remove.review.parts", { what: parts }) : t("remove.review", { count: gamesCount })} confirmTone="danger" confirmDisabled={needsFolder} onConfirm={() => setConfirming(true)} onBack={onClose} /> : null}
      {job.state === "running" ? <JobProgress title={title} progress={job.progress} onCancel={job.cancel} /> : null}
      {job.state === "error" && job.error ? <ErrorPanel error={job.error} onRetry={retry} /> : null}
      {job.state === "done" ? (
        <>
          <div className="done-head">
            <DoneBurst />
            <h3>{archivedOnly ? t("remove.archived.done", { count: (job.result?.removed ?? []).length }) : parts ? t("remove.done.parts", { what: parts, names: (job.result?.removed ?? []).join(", ") }) : t("remove.done", { names: (job.result?.removed ?? []).join(", ") })}</h3>
          </div>
          <p>{job.result?.summary}</p>
          {job.result?.copies && job.result.copies.length > 0 ? (
            <div>
              <p>{t("remove.done.copies")}</p>
              <ul className="remove-list">
                {job.result.copies.map((c) => (
                  <li key={c}>{c}</li>
                ))}
              </ul>
            </div>
          ) : null}
          <p className="drawer-note">{archivedOnly ? t("remove.archived.done.final") : parts ? t("remove.done.final.parts") : t("remove.done.final")}</p>
          <button type="button" className="btn-primary" onClick={onClose}>
            {t("common.done")}
          </button>
        </>
      ) : null}
      {confirming && plan ? (
        <ConfirmDialog
          title={archivedOnly ? t("remove.archived.confirm.title") : t("remove.confirm.title")}
          body={archivedOnly ? t("remove.archived.confirm.body", { count: (plan.removal?.games ?? []).length }) : t("remove.confirm.body", { names: gameNames })}
          confirmLabel={archivedOnly ? t("remove.archived.delete") : parts ? t("remove.delete.parts", { what: parts }) : t("remove.delete", { count: gamesCount })}
          cancelLabel={archivedOnly ? t("remove.archived.keep") : t("remove.keep")}
          danger
          onConfirm={() => void start()}
          onCancel={() => setConfirming(false)}
        >
          <ul className="remove-list">
            {(plan.removal?.games ?? []).slice(0, CONFIRM_LINES).map((g, i) => (
              <li key={`${g.name}-${i}`}>{g.archived ? t("remove.archived.confirm.line", { name: g.name }) : t("remove.confirm.line", { name: g.name, what: g.what, size: formatBytes(g.sizeBytes), frees: formatBytes(g.freesBytes) })}</li>
            ))}
            {(plan.removal?.games ?? []).length > CONFIRM_LINES ? <li>{t("remove.confirm.more", { count: (plan.removal?.games ?? []).length - CONFIRM_LINES })}</li> : null}
          </ul>
          {archivedOnly ? null : plan.removal?.export?.planned ? <p>{t("remove.confirm.copy", { dir: plan.removal.export.dir ?? "" })}</p> : <p>{t("remove.confirm.nocopy")}</p>}
        </ConfirmDialog>
      ) : null}
    </Drawer>
  );
}
