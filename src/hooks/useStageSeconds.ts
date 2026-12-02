// ./src/hooks/useStageSeconds.ts
/** How long a long job has run in all and how long its current stage has run (ticks once a second, not while the window is hidden). `stage` changing restarts the stage's clock. */
import { useEffect, useRef, useState } from "react";

export function useStageSeconds(stage: string): { stage: number; total: number } {
  const [now, setNow] = useState(() => Date.now());
  const started = useRef(Date.now());
  const stageStarted = useRef<{ key: string; at: number }>({ key: stage, at: Date.now() });
  if (stageStarted.current.key !== stage) stageStarted.current = { key: stage, at: Date.now() };
  useEffect(() => {
    const timer = window.setInterval(() => {
      if (!document.hidden) setNow(Date.now());
    }, 1000);
    return () => window.clearInterval(timer);
  }, []);
  return { stage: Math.max(0, Math.floor((now - stageStarted.current.at) / 1000)), total: Math.max(0, Math.floor((now - started.current) / 1000)) };
}
