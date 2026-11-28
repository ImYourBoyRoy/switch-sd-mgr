// ./src/views/games/AddGamesView.tsx
/** Add games wizard: where from, choose, check, add, done. Plain words, one primary button per step. */
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { FolderPlus, Search } from "lucide-react";
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import { formatBytes } from "../../api/format";
import { chooseFolder } from "../../api/folderPicker";
import { toUiError, useGamesApi } from "../../api/gamesApi";
import type { FoundGame, JobProgress as JobProgressValue, LibrarySource, Plan, SpaceCheck, StorageKind, UiError } from "../../api/types";
import { PageHeader } from "../../components/ui";
import { Badge, EmptyState, ErrorPanel, GameArt, JobProgress, LiveLoader, PlanReview, SkeletonRows, SpaceCheckBar, Stepper, UndoBar, useSnapshotOf, useToast } from "../../components/kit";
import { useGames, useJob } from "./GamesContext";

type Step = "where" | "pick" | "check" | "add" | "done";

const STATE_TONE = { new: "good", update: "info", extra: "info", have: "neutral", problem: "danger" } as const;

export function AddGamesView({ openGames }: { openGames: () => void }) {
  const api = useGamesApi();
  const { card } = useGames();
  const toast = useToast();
  const job = useJob();
  const [step, setStep] = useState<Step>("where");
  const [sources, setSources] = useState<LibrarySource[] | null>(null);
  const [found, setFound] = useState<FoundGame[] | null>(null);
  const [scanning, setScanning] = useState(false);
  const [scanProgress, setScanProgress] = useState<JobProgressValue | null>(null);
  const scanSnapshot = useSnapshotOf(scanProgress);
  const [chosen, setChosen] = useState<ReadonlySet<string>>(new Set());
  const [storage, setStorage] = useState<StorageKind>("card");
  const [plan, setPlan] = useState<Plan | null>(null);
  const [error, setError] = useState<UiError | null>(null);
  const [undoId, setUndoId] = useState<string | null>(null);
  const [space, setSpace] = useState<SpaceCheck | null>(null);
  const spaceRun = useRef(0);

  // The space check runs before anything is installed: every change of the choice asks the engine again.
  const chosenKey = [...chosen].sort().join("|");
  useEffect(() => {
    if (step !== "pick" || !card || chosen.size === 0) {
      setSpace(null);
      return;
    }
    const run = (spaceRun.current += 1);
    const timer = window.setTimeout(() => {
      api.checkSpace(card.id, { foundIds: [...chosen], storage }).then(
        (check) => {
          if (run === spaceRun.current) setSpace(check);
        },
        () => {
          if (run === spaceRun.current) setSpace(null);
        },
      );
    }, 250);
    return () => window.clearTimeout(timer);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [api, card, step, storage, chosenKey]);

  useEffect(() => {
    api.librarySources().then(setSources, (raw) => setError(toUiError(raw)));
  }, [api]);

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

  const toggleSource = async (id: string) => {
    if (!sources) return;
    setSources(await api.saveLibrarySources(sources.map((s) => (s.id === id ? { ...s, enabled: !s.enabled } : s))));
  };

  const addFolder = async () => {
    if (!sources) return;
    const path = await chooseFolder();
    if (!path) return;
    const label = path.split(/[\\/]/).filter(Boolean).pop() ?? path;
    setSources(await api.saveLibrarySources([...sources, { id: `s-${Date.now()}`, label, path, priority: sources.length + 1, enabled: true, files: 0, reachable: true }]));
  };

  const look = useCallback(async () => {
    if (!card) return;
    setScanning(true);
    setError(null);
    try {
      const result = await api.scanLibrary(card.id, setScanProgress);
      setFound(result);
      setChosen(new Set(result.filter((f) => f.state === "new" || f.state === "update" || f.state === "extra").map((f) => f.id)));
      setStep("pick");
    } catch (raw) {
      setError(toUiError(raw));
    } finally {
      setScanning(false);
      setScanProgress(null);
    }
  }, [api, card]);

  const selected = (found ?? []).filter((f) => chosen.has(f.id));
  const total = selected.reduce((s, f) => s + f.sizeBytes, 0);

  const check = async () => {
    if (!card) return;
    setError(null);
    try {
      setPlan(await api.planAdd(card.id, { foundIds: [...chosen], storage }));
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
    setFound(null);
    setPlan(null);
    setUndoId(null);
  };

  const toggle = (id: string) =>
    setChosen((current) => {
      const next = new Set(current);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });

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
            <p>{t("add.where.body")}</p>
            {!sources ? <SkeletonRows kind="sources" count={3} /> : null}
            {sources && sources.length === 0 ? <EmptyState title={t("add.where.empty")} /> : null}
            <ul className="source-list">
              {(sources ?? []).map((s) => (
                <li key={s.id} className="source-item">
                  <label className="source-label" aria-label={s.label}>
                    <input type="checkbox" checked={s.enabled} onChange={() => void toggleSource(s.id)} disabled={!s.reachable} />
                    <span>
                      <strong>{s.label}</strong>
                      <br />
                      <small>{s.reachable ? t("add.where.found", { count: s.files }) : t("add.where.offline")}</small>
                    </span>
                  </label>
                  {s.priority === 1 ? <Badge tone="info">{t("add.where.priority")}</Badge> : null}
                </li>
              ))}
            </ul>
            {scanning ? <LiveLoader scene="library" snapshot={scanSnapshot.message ? scanSnapshot : { ...scanSnapshot, message: t("add.where.looking") }} title={t("loader.title.library")} note={t("progress.canUse")} /> : null}
            <div className="wizard-footer">
              <button type="button" className="btn-secondary" onClick={() => void addFolder()}>
                <FolderPlus size={18} aria-hidden="true" /> {t("add.where.addFolder")}
              </button>
              <button type="button" className="btn-primary" onClick={() => void look()} disabled={scanning || !card?.writable || !(sources ?? []).some((s) => s.enabled)}>
                <Search size={18} aria-hidden="true" /> {t("add.where.look")}
              </button>
            </div>
          </>
        ) : null}

        {step === "pick" && found ? (
          <>
            <h2>{t("add.pick.title")}</h2>
            <p>{t("add.pick.body")}</p>
            <div className="button-row">
              <button type="button" className="btn-ghost" onClick={() => setChosen(new Set(found.filter((f) => f.state === "new" || f.state === "update" || f.state === "extra").map((f) => f.id)))}>
                {t("add.pick.selectAll")}
              </button>
              <button type="button" className="btn-ghost" onClick={() => setChosen(new Set())}>
                {t("add.pick.clear")}
              </button>
            </div>
            <ul className="found-list">
              {found.map((f) => {
                const disabled = f.state === "have" || f.state === "problem";
                return (
                  <li key={f.id} className="found-item" data-disabled={disabled}>
                    <div className="found-label">
                      <input id={`found-${f.id}`} type="checkbox" checked={chosen.has(f.id)} disabled={disabled} onChange={() => toggle(f.id)} />
                      <GameArt url={f.iconUrl} name={f.name} size="sm" />
                      <label className="found-text" htmlFor={`found-${f.id}`}>
                        <strong>{f.name}</strong>
                        <small>{f.problem ? t(`problem.${f.problem}` as StringKey) : f.brings.join(" · ")}</small>
                      </label>
                    </div>
                    <Badge tone={STATE_TONE[f.state]}>{t(`add.pick.state.${f.state}` as StringKey)}</Badge>
                    <span className="found-size">{f.sizeBytes ? formatBytes(f.sizeBytes) : ""}</span>
                  </li>
                );
              })}
            </ul>
            <fieldset className="where-fieldset">
              <legend>{t("add.pick.where")}</legend>
              <label>
                <input type="radio" name="storage" checked={storage === "card"} onChange={() => setStorage("card")} /> {t("add.pick.whereCard")}
              </label>
              <label>
                <input type="radio" name="storage" checked={storage === "console"} onChange={() => setStorage("console")} /> {t("add.pick.whereConsole")}
              </label>
            </fieldset>
            <p aria-live="polite">{chosen.size ? t("add.pick.selected", { count: chosen.size, size: formatBytes(total) }) : t("add.pick.none")}</p>
            {space ? (
              <SpaceCheckBar
                check={space}
                onDeselect={(ids) =>
                  setChosen((current) => {
                    const next = new Set(current);
                    ids.forEach((id) => next.delete(id));
                    return next;
                  })
                }
              />
            ) : null}
            <div className="wizard-footer">
              <button type="button" className="btn-secondary" onClick={() => setStep("where")}>
                {t("common.back")}
              </button>
              <button type="button" className="btn-primary" onClick={() => void check()} disabled={chosen.size === 0 || (space !== null && !space.fits)}>
                {t("common.next")}
              </button>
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
              setChosen((current) => new Set([...current].filter((id) => !ids.includes(id))));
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