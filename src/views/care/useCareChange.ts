// ./src/views/care/useCareChange.ts
/**
 * The state of one change to a card from My SD: ask for the plan (read-only), show it, and only after the person confirms prepare the files and
 * put them on the card, then show the result with an Undo, or put a finished or stopped run back. One change at a time. The engine does all the
 * work and decides every refusal (the main card, a card that changed since the plan); this only remembers where the flow is.
 */
import { useCallback, useEffect, useRef, useState } from "react";
import { toUiError, useGamesApi } from "../../api/gamesApi";
import type { CareApplyView, CarePlan, CareUndoView } from "../../api/careTypes";
import type { JobProgress, UiError } from "../../api/types";

export type CareChangeState =
  | { phase: "idle" }
  | { phase: "planning"; label: string }
  | { phase: "review"; label: string; plan: CarePlan }
  | { phase: "working"; label: string; plan: CarePlan }
  | { phase: "done"; label: string; plan: CarePlan; applied: CareApplyView }
  | { phase: "undoing"; label: string; applied: CareApplyView | null }
  | { phase: "undone"; label: string; result: CareUndoView }
  | { phase: "error"; label: string; error: UiError; where: "plan" | "work" | "undo"; plan: CarePlan | null; applied: CareApplyView | null };

export interface CareChangeControls {
  state: CareChangeState;
  progress: JobProgress | null;
  /** Ask for the plan of this change (`items` left out: everything on the card that is behind). `label` names it in the panel's title. `emptyFirmwareFolder` is the person's approval to empty a firmware folder that holds files. */
  start: (label: string, items?: string[], emptyFirmwareFolder?: boolean) => void;
  /** The person confirmed the plan on screen. */
  confirm: () => void;
  /** Put a run back (the one just made, or one found in the card's runs). */
  undo: (runId: string, label: string, applied?: CareApplyView | null) => void;
  /** Finish a run that was stopped before it finished, from its own plan. */
  resume: (planHash: string, label: string) => void;
  /** Try the step that failed again. */
  retry: () => void;
  stop: () => void;
  close: () => void;
}

export function useCareChange(cardRef: string | null, onChanged: () => void): CareChangeControls {
  const api = useGamesApi();
  const [state, setState] = useState<CareChangeState>({ phase: "idle" });
  const [progress, setProgress] = useState<JobProgress | null>(null);
  const ticket = useRef(0);
  const last = useRef<{ items?: string[]; label: string; empty?: boolean } | null>(null);
  const alive = useRef(true);
  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);

  const onProgress = useCallback((mine: number) => (event: JobProgress) => alive.current && mine === ticket.current && setProgress(event), []);

  const start = useCallback(
    (label: string, items?: string[], emptyFirmwareFolder?: boolean) => {
      if (!cardRef) return;
      const mine = (ticket.current += 1);
      last.current = { items, label, empty: emptyFirmwareFolder };
      setProgress(null);
      setState({ phase: "planning", label });
      // The click is the person's say-so for the online lookup (a plan needs the downloads' addresses and checksums).
      api.carePlan({ card: cardRef, refresh: true, items, ...(emptyFirmwareFolder ? { replace_firmware_folder: true } : {}) }, onProgress(mine)).then(
        (plan) => {
          if (!alive.current || mine !== ticket.current) return;
          setState({ phase: "review", label, plan });
          // The plan compared the real files: when it found nothing to change, the page's own counts may still say "behind", so read it again.
          if (!plan.executable && plan.refusals.length === 0) onChanged();
        },
        (raw) => alive.current && mine === ticket.current && setState({ phase: "error", label, error: toUiError(raw), where: "plan", plan: null, applied: null }),
      );
    },
    [api, cardRef, onChanged, onProgress],
  );

  const run = useCallback(
    (label: string, plan: CarePlan | null, planHash: string) => {
      if (!cardRef) return;
      const mine = (ticket.current += 1);
      setProgress(null);
      setState(plan ? { phase: "working", label, plan } : { phase: "undoing", label, applied: null });
      api.careMakeCurrent(cardRef, planHash, onProgress(mine)).then(
        (applied) => {
          if (!alive.current || mine !== ticket.current) return;
          setState(plan ? { phase: "done", label, plan, applied } : { phase: "undone", label, result: { run: applied.run, card: applied.card, state: "rolled_back", files_restored: 0, files_removed: 0, themes_switched_on: 0, summary: applied.summary } });
          onChanged();
        },
        (raw) => {
          if (!alive.current || mine !== ticket.current) return;
          const error = toUiError(raw);
          setState({ phase: "error", label, error, where: "work", plan, applied: null });
          // A partly finished update (the card's files went on, the system software did not) changed the card: the page reads it again.
          if (error.kind === "partly_updated") onChanged();
        },
      );
    },
    [api, cardRef, onChanged, onProgress],
  );

  const confirm = useCallback(() => {
    if (state.phase === "review") run(state.label, state.plan, state.plan.plan_hash);
  }, [run, state]);

  const resume = useCallback(
    (planHash: string, label: string) => {
      // A stopped run is finished from its own saved plan: nothing new is decided here.
      run(label, null, planHash);
    },
    [run],
  );

  const undo = useCallback(
    (runId: string, label: string, applied: CareApplyView | null = null) => {
      if (!cardRef) return;
      const mine = (ticket.current += 1);
      setProgress(null);
      setState({ phase: "undoing", label, applied });
      api.careUndo(cardRef, runId, onProgress(mine)).then(
        (result) => {
          if (!alive.current || mine !== ticket.current) return;
          setState({ phase: "undone", label, result });
          onChanged();
        },
        (raw) => alive.current && mine === ticket.current && setState({ phase: "error", label, error: toUiError(raw), where: "undo", plan: null, applied }),
      );
    },
    [api, cardRef, onChanged, onProgress],
  );

  const retry = useCallback(() => {
    if (state.phase !== "error") return;
    if (state.where === "plan" && last.current) start(last.current.label, last.current.items, last.current.empty);
    // The card's files were already updated and only the system software did not go in: running the same plan again would find the files changed,
    // so it is planned again from what the card holds now (the files are current, so the plan is the system software alone), shown, and confirmed once more.
    else if (state.where === "work" && state.error.kind === "partly_updated") start(state.label, ["system_software"]);
    else if (state.where === "work" && state.plan) run(state.label, state.plan, state.plan.plan_hash);
    else if (state.where === "undo" && state.applied) undo(state.applied.undo_id, state.label, state.applied);
    else setState({ phase: "idle" });
  }, [run, start, state, undo]);

  const stop = useCallback(() => void api.cancel(), [api]);
  const close = useCallback(() => {
    ticket.current += 1;
    setState({ phase: "idle" });
    setProgress(null);
  }, []);

  return { state, progress, start, confirm, undo, resume, retry, stop, close };
}
