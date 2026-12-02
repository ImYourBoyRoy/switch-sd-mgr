// ./src/views/restore/useRestore.ts
/**
 * The state of "Put my emuMMC back from a backup": the list of backup images the engine found (never a typed path), and the one restore at a time:
 * compare the card with the chosen backup (read-only, minutes), show what would change, and only after the person confirms write it, read it back, show
 * the result with an Undo, or put the restore back. The engine decides every refusal (the main card, a wrong size, a bad checksum, a card that changed
 * since the plan); this only remembers where the flow is.
 */
import { useCallback, useEffect, useRef, useState } from "react";
import { toUiError, useGamesApi } from "../../api/gamesApi";
import type { EmummcBackupImage, EmummcBackups, EmummcRestore } from "../../api/restoreTypes";
import type { JobProgress, UiError } from "../../api/types";

export interface BackupsState {
  loading: boolean;
  data: EmummcBackups | null;
  error: UiError | null;
  reload: () => void;
}

/** The backup images for one card (`card:LABEL`, so the engine can say which fit); read again on request and when the card changes. */
export function useBackups(cardRef: string | null): BackupsState {
  const api = useGamesApi();
  const [state, setState] = useState<{ loading: boolean; data: EmummcBackups | null; error: UiError | null }>({ loading: cardRef !== null, data: null, error: null });
  const ticket = useRef(0);
  const load = useCallback(() => {
    if (!cardRef) return;
    const mine = (ticket.current += 1);
    setState((s) => ({ ...s, loading: true, error: null }));
    api.emummcBackups(cardRef).then(
      (data) => mine === ticket.current && setState({ loading: false, data, error: null }),
      (raw) => mine === ticket.current && setState((s) => ({ ...s, loading: false, error: toUiError(raw) })),
    );
  }, [api, cardRef]);
  useEffect(() => {
    load();
    return () => {
      ticket.current += 1;
    };
  }, [load]);
  return { ...state, reload: load };
}

export type RestoreState =
  | { phase: "idle" }
  | { phase: "comparing"; image: EmummcBackupImage }
  | { phase: "review"; image: EmummcBackupImage; plan: EmummcRestore }
  | { phase: "working"; image: EmummcBackupImage; plan: EmummcRestore }
  | { phase: "done"; image: EmummcBackupImage; plan: EmummcRestore; applied: EmummcRestore }
  | { phase: "undoing"; image: EmummcBackupImage; applied: EmummcRestore }
  | { phase: "undone"; image: EmummcBackupImage }
  | { phase: "error"; image: EmummcBackupImage; error: UiError; where: "plan" | "work" | "undo"; plan: EmummcRestore | null; applied: EmummcRestore | null };

export interface RestoreControls {
  state: RestoreState;
  progress: JobProgress | null;
  /** Compare the card with this backup (read-only). */
  start: (image: EmummcBackupImage) => void;
  /** The person confirmed what the review showed. */
  confirm: () => void;
  /** Put the restore back (the undo file the restore saved first). */
  undo: () => void;
  retry: () => void;
  /** Stop the comparison or the preparation (never the writing: the engine cannot be interrupted there). */
  stop: () => void;
  close: () => void;
}

export function useRestore(cardRef: string | null, cardId: string | null, onChanged: () => void): RestoreControls {
  const api = useGamesApi();
  const [state, setState] = useState<RestoreState>({ phase: "idle" });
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

  const start = useCallback(
    (image: EmummcBackupImage) => {
      if (!cardRef) return;
      const mine = (ticket.current += 1);
      setProgress(null);
      setState({ phase: "comparing", image });
      api.emummcRestorePlan(cardRef, image.path, onProgress(mine)).then(
        (plan) => alive.current && mine === ticket.current && setState({ phase: "review", image, plan }),
        (raw) => alive.current && mine === ticket.current && setState({ phase: "error", image, error: toUiError(raw), where: "plan", plan: null, applied: null }),
      );
    },
    [api, cardRef, onProgress],
  );

  const run = useCallback(
    (image: EmummcBackupImage, plan: EmummcRestore) => {
      if (!cardRef) return;
      const mine = (ticket.current += 1);
      setProgress(null);
      setState({ phase: "working", image, plan });
      api.emummcRestoreApply(cardRef, image.path, plan.plan_hash, onProgress(mine)).then(
        (applied) => {
          if (!alive.current || mine !== ticket.current) return;
          setState({ phase: "done", image, plan, applied });
          onChanged();
        },
        (raw) => {
          if (!alive.current || mine !== ticket.current) return;
          setState({ phase: "error", image, error: toUiError(raw), where: "work", plan, applied: null });
          // A stopped write may have changed the card (the engine says so in its words): the page reads the card again.
          onChanged();
        },
      );
    },
    [api, cardRef, onChanged, onProgress],
  );

  const confirm = useCallback(() => {
    if (state.phase === "review" && state.plan.outcome === "planned" && state.plan.plan_hash) run(state.image, state.plan);
  }, [run, state]);

  const undoWith = useCallback(
    (image: EmummcBackupImage, applied: EmummcRestore) => {
      if (!cardId || !applied.undo_file) return;
      const mine = (ticket.current += 1);
      setProgress(null);
      setState({ phase: "undoing", image, applied });
      api.undo(cardId, applied.undo_file, onProgress(mine)).then(
        () => {
          if (!alive.current || mine !== ticket.current) return;
          setState({ phase: "undone", image });
          onChanged();
        },
        (raw) => alive.current && mine === ticket.current && setState({ phase: "error", image, error: toUiError(raw), where: "undo", plan: null, applied }),
      );
    },
    [api, cardId, onChanged, onProgress],
  );

  const undo = useCallback(() => {
    if (state.phase === "done") undoWith(state.image, state.applied);
  }, [state, undoWith]);

  const retry = useCallback(() => {
    if (state.phase !== "error") return;
    // A plan that failed is made again; a write that failed is planned again too (the card may have changed, and the engine binds the write to a fresh plan).
    if (state.where === "plan" || state.where === "work") start(state.image);
    else if (state.applied) undoWith(state.image, state.applied);
    else setState({ phase: "idle" });
  }, [start, state, undoWith]);

  const stop = useCallback(() => void api.cancel(), [api]);
  const close = useCallback(() => {
    ticket.current += 1;
    setState({ phase: "idle" });
    setProgress(null);
  }, []);

  return { state, progress, start, confirm, undo, retry, stop, close };
}
