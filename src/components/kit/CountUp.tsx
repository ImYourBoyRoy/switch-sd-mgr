// ./src/components/kit/CountUp.tsx
/**
 * A number (or a sentence built from one) that counts up the first time it is shown (`useCountUp`). While it counts, the moving digits are hidden from
 * assistive technology and the final text sits beside them for a screen reader; once it has landed, and always where motion is off, the element holds
 * one plain text node, the real value, exactly as if there were no animation.
 */
import { useCountUp } from "../../hooks/useCountUp";

export interface CountUpProps {
  value: number;
  /** How the number is written (default: a whole number). It may build a whole phrase around it. */
  format?: (value: number) => string;
  className?: string;
}

const whole = (value: number) => String(Math.round(value));

export function CountUp({ value, format = whole, className }: CountUpProps) {
  const shown = useCountUp(value);
  const final = format(value);
  if (shown === value) return <span className={className}>{final}</span>;
  return (
    <span className={className} data-counting="true">
      <span aria-hidden="true">{format(shown)}</span>
      <span className="sr-only">{final}</span>
    </span>
  );
}
