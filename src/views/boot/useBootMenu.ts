// ./src/views/boot/useBootMenu.ts
/**
 * What the Boot menu screen needs: the card's boot menu (read-only, read again after every change), whether this app may change the card and the plain
 * reason when it may not, and the one change at a time (plan, review, work, result, Undo). The engine refuses the main card and every unsafe change again,
 * whatever the screen shows: the buttons only say so first. An old answer never lands on a newly chosen card.
 */
import { useCallback, useEffect, useRef, useState } from "react";
import { t } from "../../i18n";
import { toUiError, useGamesApi } from "../../api/gamesApi";
import type { BootApplyView, BootChange, BootMenuStatus, BootPlan, BootUndoView } from "../../api/bootTypes";
import type { JobProgress, UiError } from "../../api/types";
import { useGames } from "../games/GamesContext";

export interface BootScreen {
  cardRef: string | null;
  cardName: string;
  status: BootMenuStatus | null;
  loading: boolean;
  error: UiError | null;
  reload: () => void;
  canChange: boolean;
  lookOnly: boolean;
  why: string;
  /** Changes whenever the card changed (the Undo bar reads the card's runs again when it does). */
  runsVersion: number;
}

export function useBootScreen(): BootScreen {
  const api = useGamesApi();
  const { card } = useGames();
  const cardRef = card ? `card:${card.label}` : null;
  const [status, setStatus] = useState<BootMenuStatus | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<UiError | null>(null);
  const [version, setVersion] = useState(0);
  const ticket = useRef(0);
  const load = useCallback(() => {
    if (!cardRef) return;
    const mine = (ticket.current += 1);
    setLoading(true);
    setError(null);
    api.bootMenuStatus(cardRef).then(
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
  }, [api, cardRef]);
  useEffect(() => {
    setStatus(null);
    load();
    return () => {
      ticket.current += 1;
    };
  }, [load]);
  const reload = useCallback(() => {
    setVersion((v) => v + 1);
    load();
  }, [load]);
  const lookOnly = card ? !card.writable : false;
  const canChange = Boolean(card?.writable) && status?.writable !== false && !status?.is_main;
  const why = card?.reason === "main" || status?.is_main ? t("care.why.main") : lookOnly ? t("care.why.lookOnly") : t("care.why.other");
  return { cardRef, cardName: card?.label ?? "", status, loading, error, reload, canChange, lookOnly, why, runsVersion: version };
}

export type BootChangeState =
  | { phase: "idle" }
  | { phase: "planning"; label: string; change: BootChange }
  | { phase: "review"; label: string; change: BootChange; confirm: string; plan: BootPlan }
  | { phase: "working"; label: string; plan: BootPlan; confirm: string }
  | { phase: "done"; label: string; plan: BootPlan; applied: BootApplyView }
  | { phase: "undoing"; label: string; applied: BootApplyView | null }
  | { phase: "undone"; label: string; result: BootUndoView }
  | { phase: "error"; label: string; error: UiError; where: "plan" | "work" | "undo"; change: BootChange | null; plan: BootPlan | null; confirm: string; applied: BootApplyView | null };

export interface BootChangeControls {
  state: BootChangeState;
  progress: JobProgress | null;
  /** Ask for the plan of one change (read-only). `confirm` is the words of the button that will confirm it. */
  start: (label: string, change: BootChange, confirm: string) => void;
  /** The person confirmed the plan on screen. */
  confirm: () => void;
  undo: (runId: string, label: string, applied?: BootApplyView | null) => void;
  retry: () => void;
  stop: () => void;
  close: () => void;
}

export function useBootChange(cardRef: string | null, onChanged: () => void): BootChangeControls {
  const api = useGamesApi();
  const [state, setState] = useState<BootChangeState>({ phase: "idle" });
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
    (label: string, change: BootChange, confirm: string) => {
      if (!cardRef) return;
      const mine = (ticket.current += 1);
      setProgress(null);
      setState({ phase: "planning", label, change });
      api.bootMenuPlan(cardRef, change).then(
        (plan) => alive.current && mine === ticket.current && setState({ phase: "review", label, change, confirm, plan }),
        (raw) => alive.current && mine === ticket.current && setState({ phase: "error", label, error: toUiError(raw), where: "plan", change, plan: null, confirm, applied: null }),
      );
    },
    [api, cardRef],
  );

  const run = useCallback(
    (label: string, plan: BootPlan, confirm: string, change: BootChange | null) => {
      if (!cardRef) return;
      const mine = (ticket.current += 1);
      setProgress(null);
      setState({ phase: "working", label, plan, confirm });
      api.bootMenuApply(cardRef, plan.plan_hash, onProgress(mine)).then(
        (applied) => {
          if (!alive.current || mine !== ticket.current) return;
          setState({ phase: "done", label, plan, applied });
          onChanged();
        },
        (raw) => alive.current && mine === ticket.current && setState({ phase: "error", label, error: toUiError(raw), where: "work", change, plan, confirm, applied: null }),
      );
    },
    [api, cardRef, onChanged, onProgress],
  );

  const confirm = useCallback(() => {
    if (state.phase === "review" && state.plan.executable && state.plan.plan_hash) run(state.label, state.plan, state.confirm, state.change);
  }, [run, state]);

  const undo = useCallback(
    (runId: string, label: string, applied: BootApplyView | null = null) => {
      if (!cardRef) return;
      const mine = (ticket.current += 1);
      setProgress(null);
      setState({ phase: "undoing", label, applied });
      api.bootMenuUndo(cardRef, runId, onProgress(mine)).then(
        (result) => {
          if (!alive.current || mine !== ticket.current) return;
          setState({ phase: "undone", label, result });
          onChanged();
        },
        (raw) => alive.current && mine === ticket.current && setState({ phase: "error", label, error: toUiError(raw), where: "undo", change: null, plan: null, confirm: "", applied }),
      );
    },
    [api, cardRef, onChanged, onProgress],
  );

  const retry = useCallback(() => {
    if (state.phase !== "error") return;
    if (state.where === "plan" && state.change) start(state.label, state.change, state.confirm);
    else if (state.where === "work" && state.plan) run(state.label, state.plan, state.confirm, state.change);
    else if (state.where === "undo" && state.applied) undo(state.applied.undo_id, state.label, state.applied);
    else setState({ phase: "idle" });
  }, [run, start, state, undo]);

  const stop = useCallback(() => void api.cancel(), [api]);
  const close = useCallback(() => {
    ticket.current += 1;
    setState({ phase: "idle" });
    setProgress(null);
  }, []);
  return { state, progress, start, confirm, undo, retry, stop, close };
}
