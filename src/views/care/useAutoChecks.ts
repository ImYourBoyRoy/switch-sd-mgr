// ./src/views/care/useAutoChecks.ts
/**
 * The read-only checks that follow a card being looked at, without a button: once My SD has its first look, the card's firmware is read (when the card
 * keeps an emuMMC whose console software was not read yet) and then the whole-card health check runs. Both only read: nothing is written, nothing is
 * downloaded. They go one after the other (the engine does one operation at a time) and never while a change to the card is going on. A check that
 * fails once is not retried by itself (the strip says so and the person can open Card health), so a broken card never loops. The health answer lands in the
 * shared store, so Card health opens at once with it, and the sidebar's card line is refreshed to say what the check found.
 */
import { useEffect, useRef, useState } from "react";
import { useGamesApi, useReadControls } from "../../api/gamesApi";
import type { HealthReport } from "../../api/types";
import { useGames } from "../games/GamesContext";

export interface AutoChecks {
  /** `idle`: nothing to say yet; `running`: the whole-card check is going; `done`: `report` is the answer; `failed`: it could not run (nothing is known to be wrong). */
  phase: "idle" | "running" | "done" | "failed";
  report: HealthReport | null;
}

const IDLE: AutoChecks = { phase: "idle", report: null };

export interface AutoChecksInput {
  /** The card's id (not its reference), or null. */
  cardId: string | null;
  /** The first look at a readable Switch card is in, and no change to the card is going on. */
  ready: boolean;
  /** A look at the card is running right now. */
  looking: boolean;
  /** The emuMMC's console software was not read yet and may be. */
  wantsCloser: boolean;
  lookCloser: () => void;
  /** Changes when the card was read again (a change the app made, Look again): a forgotten answer is then asked for again. */
  view: unknown;
}

export function useAutoChecks({ cardId, ready, looking, wantsCloser, lookCloser, view }: AutoChecksInput): AutoChecks {
  const api = useGamesApi();
  const { peek } = useReadControls();
  const { refreshCards } = useGames();
  const [state, setState] = useState<{ cardId: string; checks: AutoChecks } | null>(null);
  const closerTried = useRef(new Set<string>());
  const running = useRef<string | null>(null);
  const failedAt = useRef<{ cardId: string; view: unknown } | null>(null);
  const lookCloserRef = useRef(lookCloser);
  lookCloserRef.current = lookCloser;
  const refreshRef = useRef(refreshCards);
  refreshRef.current = refreshCards;

  useEffect(() => {
    if (!cardId || !ready || looking) return;
    // 1. The firmware, once per card: the page's tile says "Reading…" while this goes.
    if (wantsCloser && !closerTried.current.has(cardId)) {
      closerTried.current.add(cardId);
      lookCloserRef.current();
      return;
    }
    // 2. The whole-card check, when the shared store does not already hold one.
    if (running.current === cardId) return;
    const stored = peek(() => api.cardHealth(cardId));
    if (stored !== undefined) {
      setState((s) => (s && s.cardId === cardId && s.checks.report === stored ? s : { cardId, checks: { phase: "done", report: stored } }));
      return;
    }
    if (failedAt.current && failedAt.current.cardId === cardId && failedAt.current.view === view) return;
    running.current = cardId;
    setState((s) => ({ cardId, checks: { phase: "running", report: s && s.cardId === cardId ? s.checks.report : null } }));
    api.cardHealth(cardId).then(
      (report) => {
        if (running.current === cardId) running.current = null;
        failedAt.current = null;
        setState({ cardId, checks: { phase: "done", report } });
        void refreshRef.current();
      },
      () => {
        if (running.current === cardId) running.current = null;
        failedAt.current = { cardId, view };
        setState({ cardId, checks: { phase: "failed", report: null } });
      },
    );
  }, [api, peek, cardId, ready, looking, wantsCloser, view]);

  return state && state.cardId === cardId ? state.checks : IDLE;
}
