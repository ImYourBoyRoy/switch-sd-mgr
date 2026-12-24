// ./src/views/boot/useBootMenu.ts
/**
 * What the Boot menu screen needs: the card's boot menu (read-only, read again after every change), whether this app may change the card and the plain
 * reason when it may not, and the one change at a time (plan, review, work, result, Undo). The engine refuses the main card and every unsafe change again,
 * whatever the screen shows: the buttons only say so first. An old answer never lands on a newly chosen card.
 */
import { useCallback, useEffect, useRef, useState } from "react";
import { t } from "../../i18n";
import { toUiError, useGamesApi, useReadControls } from "../../api/gamesApi";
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
  const { peek, fresh } = useReadControls();
  const { card } = useGames();
  const cardRef = card ? `card:${card.label}` : null;
  const [status, setStatus] = useState<BootMenuStatus | null>(() => (cardRef ? (peek(() => api.bootMenuStatus(cardRef)) ?? null) : null));
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<UiError | null>(null);
  const [version, setVersion] = useState(0);
  const ticket = useRef(0);
  /** `again`: the person pressed Look again (or a change was made), so what the shared store holds is skipped. */
  const load = useCallback(
    (again = false) => {
      if (!cardRef) return;
      const mine = (ticket.current += 1);
      setLoading(true);
      setError(null);
      (again ? fresh(() => api.bootMenuStatus(cardRef)) : api.bootMenuStatus(cardRef)).then(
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
    // The card's boot menu the shared store already holds is drawn at once and not read again.
    const stored = cardRef ? peek(() => api.bootMenuStatus(cardRef)) : undefined;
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
  const reload = useCallback(() => {
    setVersion((v) => v + 1);
    load(true);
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

/** What a quick change did to one entry: moved it up or down, or took it out of the menu. */
export type QuickKind = "up" | "down" | "removed";

/** A move or a removal of one entry happens at once (no review panel): this is the short line that says so and keeps its own "Put it back". */
export type QuickMove =
  | { phase: "idle" }
  | { phase: "moving"; name: string; what: QuickKind }
  | { phase: "moved"; name: string; what: QuickKind; applied: BootApplyView }
  | { phase: "putting-back"; name: string }
  | { phase: "put-back"; name: string };

export interface BootChangeControls {
  state: BootChangeState;
  quick: QuickMove;
  /**
   * Moves one entry now: the engine's usual plan, then the usual apply (saved copy, identity and old-bytes checks, undo file), with no review panel in
   * between. A plan with a warning, a refusal or nothing to do opens the usual review instead, so a riskier or surprising move is still seen first.
   */
  move: (entry: { id: string; name: string }, direction: "up" | "down") => void;
  /**
   * Takes one entry out of the menu now, the same way: the usual plan and apply with no review panel, and "Put it back" on the line that follows.
   * Anything the plan warns about (the entry that starts by itself, the original firmware, the last way to start) still opens the review first.
   */
  remove: (entry: { id: string; name: string }) => void;
  /** Puts the last quick move back (the engine's undo) and says so on the same line. */
  putBack: () => void;
  dismissQuick: () => void;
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
  const [quick, setQuick] = useState<QuickMove>({ phase: "idle" });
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
      setQuick({ phase: "idle" });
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

  const quickChange = useCallback(
    (change: BootChange, label: string, confirm: string, name: string, what: QuickKind) => {
      if (!cardRef) return;
      const mine = (ticket.current += 1);
      setProgress(null);
      setQuick({ phase: "moving", name, what });
      api.bootMenuPlan(cardRef, change).then(
        (plan) => {
          if (!alive.current || mine !== ticket.current) return;
          const plain = plan.executable && plan.plan_hash && !plan.nothing_to_do && plan.refusals.length === 0 && plan.warnings.length === 0;
          if (!plain) {
            setQuick({ phase: "idle" });
            setState({ phase: "review", label, change, confirm, plan });
            return;
          }
          api.bootMenuApply(cardRef, plan.plan_hash, onProgress(mine)).then(
            (applied) => {
              if (!alive.current || mine !== ticket.current) return;
              onChanged();
              if (applied.verified.ok && applied.verified.unknown_content_preserved) setQuick({ phase: "moved", name, what, applied });
              else {
                // Read back differently from the plan: say so in the full result, never in one quiet line.
                setQuick({ phase: "idle" });
                setState({ phase: "done", label, plan, applied });
              }
            },
            (raw) => {
              if (!alive.current || mine !== ticket.current) return;
              setQuick({ phase: "idle" });
              setState({ phase: "error", label, error: toUiError(raw), where: "work", change, plan, confirm, applied: null });
            },
          );
        },
        (raw) => {
          if (!alive.current || mine !== ticket.current) return;
          setQuick({ phase: "idle" });
          setState({ phase: "error", label, error: toUiError(raw), where: "plan", change, plan: null, confirm, applied: null });
        },
      );
    },
    [api, cardRef, onChanged, onProgress],
  );

  const move = useCallback(
    (entry: { id: string; name: string }, direction: "up" | "down") =>
      quickChange({ action: direction === "up" ? "move_up" : "move_down", entry: entry.id }, t("boot.title.move", { name: entry.name }), t("boot.confirm.move", { name: entry.name }), entry.name, direction),
    [quickChange],
  );

  const remove = useCallback(
    (entry: { id: string; name: string }) => quickChange({ action: "remove", entry: entry.id }, t("boot.title.remove", { name: entry.name }), t("boot.confirm.remove", { name: entry.name }), entry.name, "removed"),
    [quickChange],
  );

  const putBack = useCallback(() => {
    if (!cardRef || quick.phase !== "moved") return;
    const { name, applied } = quick;
    const mine = (ticket.current += 1);
    setProgress(null);
    setQuick({ phase: "putting-back", name });
    api.bootMenuUndo(cardRef, applied.undo_id, onProgress(mine)).then(
      () => {
        if (!alive.current || mine !== ticket.current) return;
        setQuick({ phase: "put-back", name });
        onChanged();
      },
      (raw) => {
        if (!alive.current || mine !== ticket.current) return;
        setQuick({ phase: "idle" });
        setState({ phase: "error", label: t("care.undo.title"), error: toUiError(raw), where: "undo", change: null, plan: null, confirm: "", applied });
      },
    );
  }, [api, cardRef, onChanged, onProgress, quick]);

  const dismissQuick = useCallback(() => setQuick({ phase: "idle" }), []);

  const stop = useCallback(() => void api.cancel(), [api]);
  const close = useCallback(() => {
    ticket.current += 1;
    setState({ phase: "idle" });
    setProgress(null);
  }, []);
  return { state, quick, move, remove, putBack, dismissQuick, progress, start, confirm, undo, retry, stop, close };
}
