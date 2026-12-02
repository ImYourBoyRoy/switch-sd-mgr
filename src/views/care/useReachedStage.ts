// ./src/views/care/useReachedStage.ts
/** The furthest stage a long job has reached, never going back: an engine event that names no stage (or an earlier one) keeps the stage the strip is in. */
import { useEffect, useState } from "react";

export function useReachedStage<T extends string>(named: T | null, stages: readonly T[]): T {
  const [reached, setReached] = useState<T>(stages[0] as T);
  const ahead = named !== null && stages.indexOf(named) > stages.indexOf(reached);
  useEffect(() => {
    if (named !== null && ahead) setReached(named);
  }, [named, ahead]);
  return ahead && named !== null ? named : reached;
}
