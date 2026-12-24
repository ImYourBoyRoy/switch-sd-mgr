// ./src/api/callCount.ts
/**
 * Counts the calls that reach an engine (the real one or the mock), by method name. Wrap the engine, give the wrapper to `GamesApiProvider`, and the counts are what the
 * screens really asked of it after the shared store (`cachedApi.ts`) answered what it could. Used by the tests that pin "switching screens asks nothing again", and by the
 * browser preview with `?mock=1&calls=1`, which leaves the counter on `window.__engineCalls` so a scripted walk through the app can be measured.
 */
import type { GamesApi } from "./gamesApi";

export interface CallCounter {
  /** The engine to hand to `GamesApiProvider`. */
  api: GamesApi;
  /** Calls so far, by method name. */
  calls: Record<string, number>;
  /** All calls so far (the methods that only reshape what the store holds are not engine calls). */
  total: () => number;
  reset: () => void;
}

/** Methods that are not reads or writes of the engine. */
const NOT_ENGINE = new Set(["overlayGames", "setKeysPath", "cancel"]);

export function countCalls(inner: GamesApi): CallCounter {
  const calls: Record<string, number> = {};
  const api = { ...inner } as Record<string, unknown>;
  for (const name of Object.keys(inner)) {
    const member = (inner as unknown as Record<string, unknown>)[name];
    if (typeof member !== "function" || name.startsWith("subscribe") || NOT_ENGINE.has(name)) continue;
    api[name] = (...args: unknown[]) => {
      calls[name] = (calls[name] ?? 0) + 1;
      return ((inner as unknown as Record<string, (...a: unknown[]) => unknown>)[name])(...args);
    };
  }
  return {
    api: api as unknown as GamesApi,
    calls,
    total: () => Object.values(calls).reduce((sum, n) => sum + n, 0),
    reset: () => {
      for (const key of Object.keys(calls)) delete calls[key];
    },
  };
}
