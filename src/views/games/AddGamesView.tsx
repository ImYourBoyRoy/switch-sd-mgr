// ./src/views/games/AddGamesView.tsx
/**
 * Add games wizard: where from, choose, check, add, done. Plain words, one primary button per step. The folders come from the Game library
 * (this step only shows them and looks through them); the choosing step is a per-GAME list (see AddPicker), one row per game with its parts.
 */
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Search } from "lucide-react";
import { t } from "../../i18n";
import { formatBytes } from "../../api/format";
import { toUiError, useGamesApi } from "../../api/gamesApi";
import { LIBRARY_KEY_PREFIX, selectionKey } from "../../api/libraryKeys";
import type { LibrarySelection, Plan, SpaceCheck, StorageKind, UiError } from "../../api/types";
import { PageHeader } from "../../components/ui";
import { Badge, EmptyState, ErrorPanel, JobProgress, LiveLoader, PlanReview, SkeletonRows, SpaceCheckBar, Stepper, UndoBar, useSnapshotOf, useToast } from "../../components/kit";
import { useGames, useJob } from "./GamesContext";
import { AddPicker } from "./AddPicker";
import { folderCounts, folderState } from "./LibraryFolders";
import { chosenItems } from "./libraryModel";
import type { Choices } from "./libraryModel";
import { useLibraryFolders, useLibraryScan } from "./useLibrary";

type Step = "where" | "pick" | "check" | "add" | "done";

/** The game a selection key (`lib:<game>` or `lib:<game>:<parts>`) belongs to. */
const gameOfKey = (key: string): string | null => (key.startsWith(LIBRARY_KEY_PREFIX) ? (key.slice(LIBRARY_KEY_PREFIX.length).split(":")[0] ?? null) : null);

/** The running total in words: "12 games, 38.2 GB; 20.1 GB free after" (or how much is too big when it does not fit). */
function totalLine(count: number, bytes: number, space: SpaceCheck | null): string {
  const size = formatBytes(bytes);
  if (space && space.freeBytes !== null && !space.fits) return t("add.pick.total.over", { count, size, over: formatBytes(space.overByBytes) });
  if (space && space.freeBytes !== null) return t("add.pick.total", { count, size, free: formatBytes(Math.max(0, space.freeBytes - space.neededBytes)) });
  return t("add.pick.total.nofree", { count, size });
}

/** Takes the games of the given selection keys out of the choices. */
function dropKeys(current: Choices, keys: string[]): Choices {
  const gone = new Set(keys.map((key) => gameOfKey(key) ?? key));
  return new Map([...current].filter(([id]) => !gone.has(id)));
}

export interface AddGamesProps {
  openGames: () => void;
  /** Opens the Game library (where the folders are changed). */
  openLibrary?: () => void;
  /** Games chosen in the Game library: the step opens on "Choose" with these ticked. */
  preselected?: string[];
}

export function AddGamesView({ openGames, openLibrary, preselected }: AddGamesProps) {
  const api = useGamesApi();
  const { card } = useGames();
  const toast = useToast();
  const job = useJob();
  const folders = useLibraryFolders();
  const [step, setStep] = useState<Step>(preselected && preselected.length > 0 ? "pick" : "where");
  const [version, setVersion] = useState(0);
  const scan = useLibraryScan(() => {
    void folders.reload();
    setVersion((n) => n + 1);
  });
  const scanSnapshot = useSnapshotOf(scan.progress);
  const [choices, setChoices] = useState<Choices>(new Map());
  const [storage, setStorage] = useState<StorageKind>("card");
  const [plan, setPlan] = useState<Plan | null>(null);
  const [error, setError] = useState<UiError | null>(null);
  const [undoId, setUndoId] = useState<string | null>(null);
  const [space, setSpace] = useState<SpaceCheck | null>(null);
  const [selection, setSelection] = useState<LibrarySelection | null>(null);
  const spaceRun = useRef(0);

  // What is chosen is resolved by the engine (the packages, sizes and any refusal), then the space check runs before anything is installed:
  // every change of the choice asks again.
  const items = useMemo(() => chosenItems(choices), [choices]);
  const keys = useMemo(() => items.map(selectionKey), [items]);
  const itemsKey = keys.slice().sort().join("|");
  useEffect(() => {
    if (step !== "pick" || !card || items.length === 0) {
      setSpace(null);
      setSelection(null);
      return;
    }
    const run = (spaceRun.current += 1);
    const timer = window.setTimeout(() => {
      api
        .librarySelect(card.id, items)
        .then(async (picked) => {
          if (run !== spaceRun.current) return;
          setSelection(picked);
          const check = await api.checkSpace(card.id, { foundIds: keys, storage });
          if (run === spaceRun.current) setSpace(check);
        })
        .catch(() => {
          if (run === spaceRun.current) {
            setSelection(null);
            setSpace(null);
          }
        });
    }, 250);
    return () => window.clearTimeout(timer);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [api, card, step, storage, itemsKey]);

  const steps = useMemo(
    () => [
      { id: "where", label: t("add.step.where") },
      { id: "pick", label: t("add.step.pick") },
      { id: "check", label: t("add.step.check") },
      { id: "add", label: t("add.step.add") },
      { id: "done", label: t("add.step.done") },
    ],
    [],
  );

  // Why Next is off, in words (null when it can go on).
  const nextBlocked: string | null = items.length === 0 ? t("add.pick.disabled.none") : space !== null && !space.fits ? t("add.pick.disabled.over") : selection !== null && selection.games.length === 0 ? t("add.pick.disabled.refused") : null;
  const gameFolders = (folders.data?.folders ?? []).filter((f) => f.purpose === "games");
  const hasLibrary = (folders.data?.packages ?? 0) > 0;
  const look = useCallback(async () => {
    const result = await scan.start(false);
    if (result && !result.cancelled) setStep("pick");
  }, [scan]);

  const check = async () => {
    if (!card) return;
    setError(null);
    try {
      setPlan(await api.planAdd(card.id, { foundIds: keys, storage }));
      setStep("check");
    } catch (raw) {
      setError(toUiError(raw));
    }
  };

  const add = async () => {
    if (!card || !plan) return;
    setStep("add");
    const outcome = await job.run((onProgress) => api.runPlan(card.id, plan.id, onProgress));
    if (outcome) {
      setUndoId(outcome.undoId ?? null);
      setStep("done");
    }
  };

  const undo = async () => {
    if (!card || !undoId) return;
    const outcome = await job.run((onProgress) => api.undo(card.id, undoId, onProgress));
    if (outcome) {
      setUndoId(null);
      toast.push({ tone: "good", text: t("backups.done") });
      openGames();
    }
  };

  const restart = () => {
    job.reset();
    setStep("where");
    setChoices(new Map());
    setPlan(null);
    setUndoId(null);
  };

  return (
    <div className="view view-flow add-view">
      <PageHeader title={t("add.title")} subtitle={t("add.subtitle")} />
      <div className="flow-column">
      <Stepper steps={steps} current={step} label={t("add.title")} />
      {error ? <ErrorPanel error={error} onRetry={() => setError(null)} /> : null}
      {card && !card.writable ? <ErrorPanel error={{ kind: "protected", subject: card.label }} /> : null}
      <div className="flow-body">
        {step === "where" ? (
          <>
            <h2>{t("add.where.title")}</h2>
            <p>{t("add.where.library")}</p>
            {!folders.data && !folders.error ? <SkeletonRows kind="sources" count={3} /> : null}
            {folders.data && gameFolders.length === 0 ? <EmptyState title={t("add.where.empty.library")} action={openLibrary ? <button type="button" className="btn-primary" onClick={openLibrary}>{t("add.where.openLibrary")}</button> : undefined} /> : null}
            <ul className="source-list">
              {gameFolders.map((f) => {
                const state = folderState(f);
                return (
                  <li key={f.id} className="source-item">
                    <span className="source-label">
                      <span>
                        <strong title={f.path}>{f.label}</strong>
                        <br />
                        <small>{f.counts.files > 0 ? folderCounts(f) : state.text}</small>
                      </span>
                    </span>
                    <Badge tone={state.tone}>{state.text}</Badge>
                  </li>
                );
              })}
            </ul>
            {scan.scanning ? <LiveLoader scene="library" snapshot={scanSnapshot.message ? scanSnapshot : { ...scanSnapshot, message: t("add.where.looking") }} title={t("loader.title.library")} note={`${t("progress.canUse")} ${t("progress.cancelSafe")}`} actions={<button type="button" className="btn-secondary" onClick={scan.stop}>{t("progress.cancel")}</button>} /> : null}
            {scan.error ? <ErrorPanel error={scan.error} onRetry={scan.clearError} /> : null}
            <div className="wizard-footer">
              {openLibrary ? (
                <button type="button" className="btn-secondary" onClick={openLibrary}>
                  {t("add.where.manage")}
                </button>
              ) : null}
              {hasLibrary ? (
                <button type="button" className="btn-secondary" onClick={() => setStep("pick")} disabled={scan.scanning || !card?.writable}>
                  {t("add.where.choose")}
                </button>
              ) : null}
              <button type="button" className="btn-primary" onClick={() => void look()} disabled={scan.scanning || !card?.writable || !gameFolders.some((f) => f.enabled)}>
                <Search size={18} aria-hidden="true" /> {hasLibrary ? t("add.where.lookAgain") : t("add.where.look")}
              </button>
            </div>
          </>
        ) : null}

        {step === "pick" && card ? (
          <>
            <h2>{t("add.pick.title")}</h2>
            <AddPicker cardId={card.id} cardLabel={card.label} choices={choices} onChoices={setChoices} initialIds={preselected} version={version} />
            <div className="wizard-footer add-footer">
              <div className="add-bar">
                <p aria-live="polite" className="add-total">
                  {items.length === 0 ? t("add.pick.none") : totalLine(items.length, selection?.sizeBytes ?? 0, space)}
                </p>
                <fieldset className="where-fieldset where-inline">
                  <legend>{t("add.pick.where")}</legend>
                  <label>
                    <input type="radio" name="storage" checked={storage === "card"} onChange={() => setStorage("card")} /> {t("add.pick.whereCard")}
                  </label>
                  <label>
                    <input type="radio" name="storage" checked={storage === "console"} onChange={() => setStorage("console")} /> {t("add.pick.whereConsole")}
                  </label>
                </fieldset>
                {selection && selection.refused.length > 0 ? (
                  <p className="drawer-note">
                    {selection.refused.map((r) => r.label).join(", ")}: {t("library.cant.damaged")}
                  </p>
                ) : null}
                {space ? <SpaceCheckBar check={space} onDeselect={(ids) => setChoices((current) => dropKeys(current, ids))} /> : null}
              </div>
              <div className="add-actions">
                <button type="button" className="btn-secondary" onClick={() => setStep("where")}>
                  {t("common.back")}
                </button>
                {nextBlocked ? (
                  <span className="add-why" id="add-why">
                    {nextBlocked}
                  </span>
                ) : null}
                <button type="button" className="btn-primary" onClick={() => void check()} disabled={nextBlocked !== null} aria-describedby={nextBlocked ? "add-why" : undefined}>
                  {t("common.next")}
                </button>
              </div>
            </div>
          </>
        ) : null}

        {step === "check" && plan ? (
          <PlanReview
            plan={plan}
            confirmLabel={t("add.check.confirm")}
            onConfirm={() => void add()}
            onBack={() => setStep("pick")}
            onDeselect={(ids) => {
              setChoices((current) => dropKeys(current, ids));
              setStep("pick");
            }}
          />
        ) : null}

        {step === "add" ? (
          job.state === "error" && job.error ? (
            <ErrorPanel error={job.error} onRetry={() => void add()} />
          ) : (
            <JobProgress title={t("add.running.title")} progress={job.progress} onCancel={job.cancel} />
          )
        ) : null}

        {step === "done" ? (
          <>
            <h2>{t("add.done.title")}</h2>
            <p>{t("add.done.body", { count: plan?.items.length ?? 0 })}</p>
            {undoId ? <UndoBar message={t("run.undoHint")} onUndo={() => void undo()} onDismiss={() => setUndoId(null)} /> : null}
            <div className="wizard-footer">
              <button type="button" className="btn-secondary" onClick={restart}>
                {t("add.done.again")}
              </button>
              <button type="button" className="btn-primary" onClick={openGames}>
                {t("add.done.see")}
              </button>
            </div>
          </>
        ) : null}
      </div>
      </div>
    </div>
  );
}