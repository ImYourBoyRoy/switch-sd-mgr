// ./src/components/kit/Segmented.tsx
/** A segmented control: a group of buttons of which one is chosen (`aria-pressed`, or `aria-checked` in a radio group), with the thumb that slides under the chosen one. */
import type { ReactNode } from "react";
import { useSlidingThumb } from "../../hooks/useSlidingThumb";

export interface SegmentedProps {
  role: "group" | "radiogroup";
  "aria-label": string;
  children: ReactNode;
}

export function Segmented({ role, "aria-label": label, children }: SegmentedProps) {
  const ref = useSlidingThumb<HTMLDivElement>();
  return (
    <div className="segmented" role={role} aria-label={label} ref={ref}>
      {children}
    </div>
  );
}
