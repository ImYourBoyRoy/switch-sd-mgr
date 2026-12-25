// ./src/hooks/useMotionRoot.ts
/** Installs the window-wide motion listeners (the hidden-window switch and the pointer spotlight, `lib/motionRoot.ts`) for as long as the app is mounted. */
import { useEffect } from "react";
import { installMotionRoot } from "../lib/motionRoot";

export function useMotionRoot(): void {
  useEffect(() => installMotionRoot(), []);
}
