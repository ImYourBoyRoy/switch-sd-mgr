// ./src/views/own/useOwnFiles.ts
/**
 * What the "Your own files" tile and panel need: the folder set against the chosen card (read-only, read again after every change), and the one
 * change at a time: plan, review, work, result, Undo; plus the other direction (keep what is on the card in the folder). The engine refuses the
 * main card and every unsafe write again, whatever the screen shows. An old answer never lands on a newly chosen card.
 */
import { useCallback, useEffect, useRef, useState } from "react";
import { toUiError, useGamesApi, useReadControls } from "../../api/gamesApi";
import type { CareUndoView } from "../../api/careTypes";
import type { OwnApplyView, OwnFilesView, OwnSaveView } from "../../api/ownTypes";
import type { JobProgress, UiError } from "../../api/types";

export interface OwnStatus {
  status: OwnFilesView | null;
  loading: boolean;
  error: UiError | null;
  reload: () => void;
}

export function useOwnStatus(cardRef: string | null): OwnStatus {
  const api = useGamesApi();
  const { peek, fresh } = useReadControls();
  const [status, setStatus] = useState<OwnFilesView | null>(() => (cardRef ? (peek(() => api.ownFilesStatus(cardRef)) ?? null) : null));
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<UiError | null>(null);
  const ticket = useRef(0);
  /** `again`: the person pressed a button that means "look again", so what the shared store holds is skipped. */
  const load = useCallback(
    (again = false) => {
    if (!cardRef) return;
    const mine = (ticket.current += 1);
    setLoading(true);
    setError(null);
    (again ? fresh(() => api.ownFilesStatus(cardRef)) : api.ownFilesStatus(cardRef)).then(
      (found) => {
        if (mine !== ticket.current) return;
        setStatus(found);
        setLoading(false);
      },
      (raw) => {
        if (mine !== ticket.current) return;
        setError(toUiError(raw));
        setLoading(false);
      },
    );
    },
    [api, fresh, cardRef],
  );
  useEffect(() => {
    const stored = cardRef ? peek(() => api.ownFilesStatus(cardRef)) : undefined;
    if (stored !== undefined) {
      setStatus(stored);
      setLoading(false);
      return;
    }
    setStatus(null);
    load();
    return () => {
      ticket.current += 1;
    };
  }, [api, peek, cardRef, load]);
  const reload = useCallback(() => load(true), [load]);
  return { status, loading, error, reload };
}

export type OwnFlowState =
  | { phase: "idle" }
  | { phase: "planning"; replace: boolean }
  | { phase: "review"; plan: OwnFilesView }
  | { phase: "working"; plan: OwnFilesView }
  | { phase: "done"; plan: OwnFilesView; applied: OwnApplyView }
  | { phase: "undoing"; applied: OwnApplyView | null }
  | { phase: "undone"; result: CareUndoView }
  | { phase: "save-planning" }
  | { phase: "save-review"; plan: OwnSaveView }
  | { phase: "saving"; plan: OwnSaveView }
  | { phase: "saved"; result: OwnSaveView }
  | { phase: "error"; error: UiError; where: "plan" | "work" | "undo" | "save-plan" | "save"; replace: boolean; plan: OwnFilesView | null; savePlan: OwnSaveView | null; applied: OwnApplyView | null };

export interface OwnFlow {
  state: OwnFlowState;
  progress: JobProgress | null;
  /** Ask for the plan (read-only). `replace` also plans the files that differ. */
  start: (replace?: boolean) => void;
  /** The person confirmed the plan on screen. */
  confirm: () => void;
  undo: (applied: OwnApplyView) => void;
  startSave: () => void;
  confirmSave: () => void;
  retry: () => void;
  stop: () => void;
  close: () => void;
}

export function useOwnFlow(cardRef: string | null, onChanged: () => void): OwnFlow {
  const api = useGamesApi();
  const [state, setState] = useState<OwnFlowState>({ phase: "idle" });
  const [progress, setProgress] = useState<JobProgress | null>(null);
  const ticket = useRef(0);
  const alive = useRef(true);
  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);
  const onProgress = useCallback((mine: number) => (event: JobProgress) => alive.current && mine === ticket.current && setProgress(event), []);
  const fail = (mine: number, raw: unknown, where: "plan" | "work" | "undo" | "save-plan" | "save", extra: { replace?: boolean; plan?: OwnFilesView | null; savePlan?: OwnSaveView | null; applied?: OwnApplyView | null }) => {
    if (alive.current && mine === ticket.current) setState({ phase: "error", error: toUiError(raw), where, replace: extra.replace ?? false, plan: extra.plan ?? null, savePlan: extra.savePlan ?? null, applied: extra.applied ?? null });
  };

  const start = useCallback(
    (replace = false) => {
      if (!cardRef) return;
      const mine = (ticket.current += 1);
      setProgress(null);
      setState({ phase: "planning", replace });
      api.ownFilesPlan(cardRef, replace).then(
        (plan) => alive.current && mine === ticket.current && setState({ phase: "review", plan }),
        (raw) => fail(mine, raw, "plan", { replace }),
      );
    },
    [api, cardRef],
  );

  const run = useCallback(
    (plan: OwnFilesView) => {
      if (!cardRef) return;
      const mine = (ticket.current += 1);
      setProgress(null);
      setState({ phase: "working", plan });
      api.ownFilesApply(cardRef, plan.plan_hash, onProgress(mine)).then(
        (applied) => {
          if (!alive.current || mine !== ticket.current) return;
          setState({ phase: "done", plan, applied });
          onChanged();
        },
        (raw) => fail(mine, raw, "work", { replace: plan.replace_different, plan }),
      );
    },
    [api, cardRef, onChanged, onProgress],
  );

  const confirm = useCallback(() => {
    if (state.phase === "review" && state.plan.executable && state.plan.plan_hash) run(state.plan);
  }, [run, state]);

  const undo = useCallback(
    (applied: OwnApplyView) => {
      if (!cardRef) return;
      const mine = (ticket.current += 1);
      setProgress(null);
      setState({ phase: "undoing", applied });
      api.ownFilesUndo(cardRef, applied.undo_id, onProgress(mine)).then(
        (result) => {
          if (!alive.current || mine !== ticket.current) return;
          setState({ phase: "undone", result });
          onChanged();
        },
        (raw) => fail(mine, raw, "undo", { applied }),
      );
    },
    [api, cardRef, onChanged, onProgress],
  );

  const startSave = useCallback(() => {
    if (!cardRef) return;
    const mine = (ticket.current += 1);
    setProgress(null);
    setState({ phase: "save-planning" });
    api.ownFilesSavePlan(cardRef).then(
      (plan) => alive.current && mine === ticket.current && setState({ phase: "save-review", plan }),
      (raw) => fail(mine, raw, "save-plan", {}),
    );
  }, [api, cardRef]);

  const saveRun = useCallback(
    (plan: OwnSaveView) => {
      if (!cardRef) return;
      const mine = (ticket.current += 1);
      setProgress(null);
      setState({ phase: "saving", plan });
      api.ownFilesSave(cardRef, plan.plan_hash).then(
        (result) => {
          if (!alive.current || mine !== ticket.current) return;
          setState({ phase: "saved", result });
          onChanged();
        },
        (raw) => fail(mine, raw, "save", { savePlan: plan }),
      );
    },
    [api, cardRef, onChanged],
  );

  const confirmSave = useCallback(() => {
    if (state.phase === "save-review" && state.plan.executable && state.plan.plan_hash) saveRun(state.plan);
  }, [saveRun, state]);

  const retry = useCallback(() => {
    if (state.phase !== "error") return;
    if (state.where === "plan") start(state.replace);
    else if (state.where === "work" && state.plan) run(state.plan);
    else if (state.where === "undo" && state.applied) undo(state.applied);
    else if (state.where === "save-plan") startSave();
    else if (state.where === "save" && state.savePlan) saveRun(state.savePlan);
    else setState({ phase: "idle" });
  }, [run, saveRun, start, startSave, state, undo]);

  const stop = useCallback(() => void api.cancel(), [api]);
  const close = useCallback(() => {
    ticket.current += 1;
    setState({ phase: "idle" });
    setProgress(null);
  }, []);
  return { state, progress, start, confirm, undo, startSave, confirmSave, retry, stop, close };
}
