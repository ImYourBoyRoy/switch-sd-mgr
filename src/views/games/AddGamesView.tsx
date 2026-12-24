// ./src/views/games/AddGamesView.tsx
/**
 * Add games wizard in three steps the person can see: Folders, Games, Review (checking, adding and the finished screen all belong to Review, so the bar
 * does not count work the person does not do). Plain words, one primary button per step. The folders are managed on the first step itself (add, look
 * through, see inside, open, rename, pause, remove: the same rows as the Game library); the choosing step is a per-GAME list (see AddPicker), one row
 * per game with its parts. A step already done is a button that goes back to it and says what was decided there.
 */
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { t } from "../../i18n";
import { formatBytes } from "../../api/format";
import { toUiError, useGamesApi } from "../../api/gamesApi";
import { LIBRARY_KEY_PREFIX, selectionKey } from "../../api/libraryKeys";
import type { LibraryGame, LibrarySelection, Plan, SpaceCheck, StorageKind, UiError } from "../../api/types";
import { PageHeader } from "../../components/ui";
import { COMPLETE, DoneBurst, ErrorPanel, JobProgress, LiveLoader, PlanReview, SkeletonRows, SpaceCheckBar, Stepper, UndoBar, useSnapshotOf, useToast } from "../../components/kit";
import { useGames, useJob } from "./GamesContext";
import { AddPicker } from "./AddPicker";
import { AddWhere } from "./AddWhere";
import { LibraryFolders } from "./LibraryFolders";
import { isUsable } from "./addWhereModel";
import { chosenItems, isAddable } from "./libraryModel";
import type { Choice, Choices } from "./libraryModel";
import { useFolderActions } from "./useFolderActions";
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
  /** Opens the screen where room is made (the "no room" error offers it). */
  openRoom?: () => void;
  /**
   * The deep link: application ids (16 hex digits) of games to add, from the Game library or any other screen. The wizard opens on "Choose" with
   * those games ticked. A game that is not in the library is left out with a plain sentence; when none of them can be followed the wizard opens on
   * "Where from" and says why. Absent or empty: the wizard opens on "Where from", exactly as before.
   */
  preselected?: string[];
}

export function AddGamesView({ openGames, openRoom, preselected }: AddGamesProps) {
  const api = useGamesApi();
  const { card } = useGames();
  const toast = useToast();
  const job = useJob();
  const folders = useLibraryFolders();
  const wanted = (preselected ?? []).join(",");
  const [step, setStep] = useState<Step>(wanted ? "pick" : "where");
  // True once the choosing step has been left: coming back to it keeps the choices instead of ticking the ready games again.
  const [picked, setPicked] = useState(false);
  // The deep link is checked against the library before the step opens: "checking" shows a short skeleton, "done" the step.
  const [linking, setLinking] = useState(wanted !== "");
  const [notice, setNotice] = useState<{ step: Step; texts: string[] }>({ step: "where", texts: [] });
  const [version, setVersion] = useState(0);
  const scan = useLibraryScan(() => {
    void folders.reload();
    setVersion((n) => n + 1);
  });
  const scanSnapshot = useSnapshotOf(scan.progress);
  // The folder rows' own actions: the label of the folder being looked through on its own, open, rename. A rename or a folder change makes the list read again.
  const [lookingAt, setLookingAt] = useState<string | null>(null);
  const folderActions = useFolderActions(folders, () => setVersion((n) => n + 1));
  const [choices, setChoices] = useState<Choices>(new Map());
  const [storage, setStorage] = useState<StorageKind>("card");
  const [plan, setPlan] = useState<Plan | null>(null);
  const [error, setError] = useState<UiError | null>(null);
  const [undoId, setUndoId] = useState<string | null>(null);
  const [unchecked, setUnchecked] = useState(false);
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

  // The folders the app can read right now (a paused or unreachable one is not counted as somewhere games come from).
  const gameFolders = (folders.data?.folders ?? []).filter(isUsable);
  // Three steps; adding and the finished screen are part of the last one. What was decided is said under a step once it is behind the person.
  const stepId = step === "where" ? "where" : step === "pick" ? "pick" : step === "check" || step === "add" ? "review" : COMPLETE;
  const steps = [
    { id: "where", label: t("add.step.where"), hint: t("add.step.hint.folders", { count: gameFolders.length }) },
    { id: "pick", label: t("add.step.pick"), hint: t("add.step.hint.chosen", { count: items.length }) },
    { id: "review", label: t("add.step.review") },
  ];
  // Going back is possible while the person is choosing or checking, never while games are being added.
  const goBackTo = step === "pick" || step === "check" ? (id: string) => (id === "where" ? go("where") : id === "pick" ? setStep("pick") : undefined) : undefined;

  // Why Next is off, in words (null when it can go on).
  const nextBlocked: string | null = items.length === 0 ? t("add.pick.disabled.none") : space !== null && !space.fits ? t("add.pick.disabled.over") : selection !== null && selection.games.length === 0 ? t("add.pick.disabled.refused") : null;
  const hasLibrary = (folders.data?.packages ?? 0) > 0;
  const go = (next: Step) => {
    if (step === "pick") setPicked(true);
    setStep(next);
  };
  // Looks through the folders; `andChoose` goes on to choosing when it finished, otherwise the rows here show what was found.
  const look = useCallback(
    async (andChoose: boolean, folder?: string) => {
      setLookingAt(folder ?? null);
      const result = await scan.start(false, folder);
      setLookingAt(null);
      if (andChoose && result && !result.cancelled) setStep("pick");
    },
    [scan],
  );

  // The deep link: keep the games that can be added, say in plain words about the ones that cannot, and fall back to "Where from" when none is left.
  useEffect(() => {
    if (!wanted || !card) return;
    let alive = true;
    const ids = wanted.split(",");
    api.libraryList({ query: "", filters: [], sort: "name", group: "none", cardId: card.id }).then(
      (list) => {
        if (!alive) return;
        const rows = new Map<string, LibraryGame>(list.rows.map((r) => [r.id, r]));
        const ok = ids.filter((id) => {
          const row = rows.get(id);
          return row !== undefined && isAddable(row);
        });
        const have = ids.flatMap((id) => rows.get(id) ?? []).filter((r) => !isAddable(r));
        const missing = ids.filter((id) => !rows.has(id));
        const texts: string[] = [];
        if (have.length > 0) texts.push(t("add.pick.notice.have", { count: have.length, names: have.map((r) => r.label).join(", ") }));
        const nothingToDo = ok.length === 0 && have.length === 0;
        if (missing.length > 0) texts.push(nothingToDo ? t(missing.length === 1 ? "add.where.notice.missing" : "add.where.notice.missing_many", { count: missing.length }) : t("add.pick.notice.missing", { count: missing.length }));
        setChoices(new Map(ok.map((id) => [id, { mode: "default" } as Choice])));
        setPicked(true);
        setStep(nothingToDo ? "where" : "pick");
        setNotice({ step: nothingToDo ? "where" : "pick", texts });
        setLinking(false);
      },
      (raw) => {
        if (!alive) return;
        setError(toUiError(raw));
        setStep("where");
        setLinking(false);
      },
    );
    return () => {
      alive = false;
    };
    // The link is checked once per card and list of games (the workspace remounts the wizard when either changes).
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [api, card?.id, wanted]);

  const check = async () => {
    if (!card) return;
    setError(null);
    try {
      setPlan(await api.planAdd(card.id, { foundIds: keys, storage }));
      go("check");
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
      setUnchecked(outcome.summary === t("run.done.unchecked"));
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

  // "Add more": a fresh choosing step when the folders hold games (the list is read again), else the first step.
  const restart = () => {
    job.reset();
    setStep(hasLibrary ? "pick" : "where");
    // Nothing is ticked on its own this time: the person already chose once.
    setPicked(true);
    setChoices(new Map());
    setPlan(null);
    setUndoId(null);
    setVersion((n) => n + 1);
  };
  // After a failed add the plan is dropped and the person goes back to what they chose (nothing was lost).
  const backToChoices = () => {
    job.reset();
    setPlan(null);
    setStep("pick");
  };

  return (
    <div className="view view-flow add-view">
      <PageHeader title={t("add.title")} subtitle={t("add.subtitle")} />
      <div className="flow-column">
      <Stepper steps={steps} current={stepId} label={t("add.title")} onSelect={goBackTo} />
      {error ? <ErrorPanel error={error} onRetry={() => setError(null)} /> : null}
      {card && !card.writable ? <ErrorPanel error={{ kind: "protected", subject: card.label }} /> : null}
      <div className="flow-body">
        {step === "where" && !linking ? (
          <AddWhere
            folders={folders.data}
            failed={folders.error !== null}
            scanning={scan.scanning}
            writable={card?.writable === true}
            onAddFolder={() => void folders.add("games").then(() => setVersion((n) => n + 1))}
            onLookHere={(folder) => void look(false, folder)}
            onLookThenChoose={() => void look(true)}
            onChoose={() => go("pick")}
            manager={
              folders.data ? (
                <LibraryFolders
                  embedded
                  open
                  onToggleOpen={() => undefined}
                  folders={folders.data.folders}
                  busy={scan.scanning}
                  lookingAt={lookingAt}
                  lastScan={folders.data.lastScan ?? null}
                  onAdd={() => void folders.add("games").then(() => setVersion((n) => n + 1))}
                  onLook={(f) => void look(false, f.label)}
                  onRetry={() => void folders.reload()}
                  onOpen={folderActions.open}
                  onRename={folderActions.rename}
                  can={folderActions.can}
                  onSetEnabled={(f, enabled) => void folders.setEnabled(f.label, enabled).then(() => setVersion((n) => n + 1))}
                  onRemove={(f) => void folders.remove(f.label).then(() => setVersion((n) => n + 1))}
                />
              ) : null
            }
            notices={notice.step === "where" ? notice.texts : []}
          >
            {scan.scanning ? <LiveLoader scene="library" snapshot={scanSnapshot.message ? scanSnapshot : { ...scanSnapshot, message: t("add.where.looking") }} title={t("loader.title.library")} note={`${t("progress.canUse")} ${t("progress.cancelSafe")}`} actions={<button type="button" className="btn-secondary" onClick={scan.stop}>{t("progress.cancel")}</button>} /> : null}
            {scan.summary?.cancelled ? <p className="add-where-note" role="status" data-tone="quiet">{t("add.where.stopped")}</p> : null}
            {scan.error ? <ErrorPanel error={scan.error} onRetry={scan.clearError} /> : null}
          </AddWhere>
        ) : null}

        {linking ? (
          <>
            <h2>{t("add.pick.title")}</h2>
            <p role="status">{t("add.where.checking")}</p>
            <SkeletonRows kind="found" count={3} />
          </>
        ) : null}

        {step === "pick" && card && !linking ? (
          <>
            <h2>{t("add.pick.title")}</h2>
            {notice.step === "pick"
              ? notice.texts.map((text) => (
                  <p key={text} className="add-where-note" role="status" data-tone="notice">
                    {text}
                  </p>
                ))
              : null}
            <AddPicker cardId={card.id} cardLabel={card.label} choices={choices} onChoices={setChoices} fresh={!picked} onLookFirst={() => go("where")} version={version} />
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
                <button type="button" className="btn-secondary" onClick={() => go("where")}>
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
            where={t(storage === "card" ? "add.check.where.card" : "add.check.where.console", { card: card?.label ?? "" })}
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
            <>
              <ErrorPanel error={job.error} onRetry={() => void add()} onAction={openRoom && job.error.kind === "no_space" ? () => openRoom() : undefined} />
              <div className="add-error-back">
                <button type="button" className="btn-secondary" onClick={backToChoices}>
                  {t("add.error.back")}
                </button>
              </div>
            </>
          ) : (
            <JobProgress title={t("add.running.title")} progress={job.progress} onCancel={job.cancel} />
          )
        ) : null}

        {step === "done" ? (
          <>
            <div className="done-head">
              <DoneBurst />
              <h2>{t("add.done.title")}</h2>
            </div>
            <p>{t(unchecked ? "add.done.unchecked" : "add.done.body", { count: plan?.items.length ?? 0 })}</p>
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