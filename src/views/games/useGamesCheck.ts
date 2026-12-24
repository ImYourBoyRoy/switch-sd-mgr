// ./src/views/games/useGamesCheck.ts
/**
 * Two small hooks for "Check my games". `useGamesCheckRun` is the check itself as a few states (not started, running, a result, stopped, an error): READ ONLY, so unlike
 * `useJob` it never tells the screens a change was applied. `useCheckMemory` is what the app remembers per card between visits (a few lines in `localStorage`), read by
 * My SD, Games and Card health for their one quiet line.
 */
import { useCallback, useEffect, useRef, useState } from "react";
import { toUiError, useGamesApi } from "../../api/gamesApi";
import type { GamesCheck, JobProgress, UiError } from "../../api/types";
import { useRememberedState } from "../../components/native";
import { REMEMBER_KEY, cardKeyOf, isRememberedChecks, rememberable } from "./gamesCheckModel";
import type { RememberedCheck, RememberedChecks } from "./gamesCheckModel";

export type CheckPhase = { kind: "before" } | { kind: "running" } | { kind: "result"; check: GamesCheck } | { kind: "stopped" } | { kind: "error"; error: UiError };

export function useGamesCheckRun(cardId: string, only: string[] | undefined, onChecked?: (check: GamesCheck) => void) {
  const api = useGamesApi();
  const [phase, setPhase] = useState<CheckPhase>({ kind: "before" });
  const [progress, setProgress] = useState<JobProgress | null>(null);
  const mounted = useRef(true);
  const running = useRef(false);
  const latest = useRef(onChecked);
  latest.current = onChecked;
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
      // Leaving the screen while the card is being read stops the read (the engine runs one thing at a time, and nobody is waiting for the answer).
      if (running.current) void api.cancel().catch(() => undefined);
    };
  }, [api]);

  const start = useCallback(async () => {
    running.current = true;
    setPhase({ kind: "running" });
    setProgress(null);
    try {
      const check = await api.checkGames(cardId, only, (event) => mounted.current && setProgress(event));
      running.current = false;
      if (!mounted.current) return;
      setPhase({ kind: "result", check });
      latest.current?.(check);
    } catch (raw) {
      running.current = false;
      if (!mounted.current) return;
      const error = toUiError(raw);
      setPhase(error.kind === "cancelled" ? { kind: "stopped" } : { kind: "error", error });
    }
  }, [api, cardId, only]);

  const stop = useCallback(() => void api.cancel().catch(() => undefined), [api]);
  return { phase, progress, start, stop };
}

/** What was last found on each card (by its name), kept on this computer. A check of one game is not kept (it says nothing about the card). */
export function useCheckMemory(card: string | null | undefined): { remembered: RememberedCheck | undefined; remember: (check: GamesCheck) => void } {
  const [all, setAll] = useRememberedState<RememberedChecks>(REMEMBER_KEY, {}, isRememberedChecks);
  const key = card ? cardKeyOf(card) : null;
  const remember = useCallback(
    (check: GamesCheck) => {
      const summary = rememberable(check);
      if (!summary || !key) return;
      setAll((current) => ({ ...current, [key]: summary }));
    },
    [key, setAll],
  );
  return { remembered: key ? all[key] : undefined, remember };
}
