// ./src/views/games/useClonePlan.ts
/**
 * Keeps the clone plan current: whenever the request changes it asks the engine again after a short pause (so ticking several boxes asks
 * once), one question at a time (the engine reads the whole card for each), and drops an answer that is no longer about the current
 * request. `stale` is true while the plan on screen is not the plan for the current request, so the Clone button can stay grey meanwhile.
 */
import { useCallback, useEffect, useRef, useState } from "react";
import { toUiError, useGamesApi } from "../../api/gamesApi";
import type { ClonePlan, CloneRequest, JobProgress, UiError } from "../../api/types";
import { requestKey } from "./cloneState";

export const CLONE_DEBOUNCE_MS = 450;

export function useClonePlan(request: CloneRequest | null, debounceMs = CLONE_DEBOUNCE_MS) {
  const api = useGamesApi();
  const [planned, setPlanned] = useState<{ key: string; source: string; plan: ClonePlan } | null>(null);
  const [error, setError] = useState<{ key: string; error: UiError } | null>(null);
  const [loading, setLoading] = useState(false);
  const [progress, setProgress] = useState<JobProgress | null>(null);
  const key = requestKey(request);
  const latest = useRef({ key, request });
  latest.current = { key, request };
  const busy = useRef(false);
  const mounted = useRef(true);
  const [again, setAgain] = useState(0);

  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);

  const run = useCallback(async () => {
    if (busy.current) return; // the running question hands over to the newest one when it ends
    const { key: askedKey, request: asked } = latest.current;
    if (!asked) return;
    busy.current = true;
    setLoading(true);
    try {
      const plan = await api.clonePlan(asked, (p) => mounted.current && setProgress(p));
      if (mounted.current) {
        setPlanned({ key: askedKey, source: asked.source, plan });
        setError((e) => (e && e.key === askedKey ? null : e));
      }
    } catch (raw) {
      if (mounted.current) setError({ key: askedKey, error: toUiError(raw) });
    } finally {
      busy.current = false;
      if (mounted.current) {
        setLoading(false);
        setProgress(null);
        // The person changed something while the engine was reading the card: ask again for the newest request.
        if (latest.current.key !== askedKey) setAgain((n) => n + 1);
      }
    }
  }, [api]);

  useEffect(() => {
    if (!key) return;
    const timer = window.setTimeout(() => void run(), planned ? debounceMs : 0);
    return () => window.clearTimeout(timer);
    // `planned` only decides the first pause; it must not restart the timer when an answer arrives.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key, again, run, debounceMs]);

  // A plan about another source card is never shown for this one.
  const plan = planned && request && planned.source === request.source ? planned.plan : null;
  const failed = error !== null && error.key === key;
  const stale = key !== "" && (plan === null || planned?.key !== key) && !failed;
  const retry = useCallback(() => {
    setError(null);
    setAgain((n) => n + 1);
  }, []);
  const cancel = useCallback(() => void api.cancel(), [api]);
  return { plan, error: failed ? error.error : null, loading, stale, progress, retry, cancel };
}
