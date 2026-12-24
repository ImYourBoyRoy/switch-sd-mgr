// ./src/components/native/useRememberedState.ts
/**
 * `useState` that keeps its value for next time (localStorage, key `ssm.ui.<name>.v1`; see `nativeStorage.ts`). The first render reads the remembered value (or `initial`), every
 * change writes it. Safe where storage is blocked and where there is no window.
 */
import { useCallback, useRef, useState } from "react";
import { readRemembered, writeRemembered } from "../../lib/nativeStorage";

export function useRememberedState<T>(name: string, initial: T, valid?: (value: unknown) => value is T): [T, (next: T | ((current: T) => T)) => void] {
  const [value, setValue] = useState<T>(() => readRemembered(name, initial, valid));
  const latest = useRef(value);
  const set = useCallback(
    (next: T | ((current: T) => T)) => {
      const resolved = typeof next === "function" ? (next as (current: T) => T)(latest.current) : next;
      latest.current = resolved;
      setValue(resolved);
      writeRemembered(name, resolved);
    },
    [name],
  );
  return [value, set];
}
