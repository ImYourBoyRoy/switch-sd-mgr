// ./src/components/native/usePageRefresh.ts
/** A screen calls this with the action that reads it again; F5 and Ctrl+R then run it while the screen is shown (see `lib/nativeRefresh.ts`). */
import { useEffect, useRef } from "react";
import { registerPageRefresh } from "../../lib/nativeRefresh";

export function usePageRefresh(refresh: () => void, enabled = true): void {
  const latest = useRef(refresh);
  useEffect(() => {
    latest.current = refresh;
  });
  useEffect(() => {
    if (!enabled) return;
    return registerPageRefresh(() => latest.current());
  }, [enabled]);
}
