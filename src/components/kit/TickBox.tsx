/**
 * A checkbox with a big hit area, for choosing several things in a list (the rows of Homebrew and the header of each of its lists). The native input covers the whole
 * 2.75 rem square, so a click anywhere in it works, Space toggles it from the keyboard, a screen reader reads its label and its half-ticked ("mixed") state, and a
 * shift-click (or Shift+Space) is reported, so the screen can choose a whole run of rows. The drawn box and mark sit behind it; the focus ring is drawn on the box.
 */
import { useEffect, useRef } from "react";
import { Check, Minus } from "lucide-react";

export interface TickBoxProps {
  checked: boolean;
  /** Some, but not all, of a list is chosen (a header checkbox): drawn with a dash, read as "mixed". */
  indeterminate?: boolean;
  /** The spoken name: it names the thing ("Select sys-patch"). */
  label: string;
  /** The person clicked it; `shift` is true for a shift-click (a run of rows). */
  onToggle: (shift: boolean) => void;
  disabled?: boolean;
}

export function TickBox({ checked, indeterminate = false, label, onToggle, disabled }: TickBoxProps) {
  const input = useRef<HTMLInputElement>(null);
  const mixed = indeterminate && !checked;
  useEffect(() => {
    if (input.current) input.current.indeterminate = mixed;
  }, [mixed]);
  return (
    <span className="tick-box" data-checked={checked ? "true" : "false"} data-mixed={mixed ? "true" : undefined} data-disabled={disabled ? "true" : undefined}>
      <input ref={input} type="checkbox" checked={checked} disabled={disabled} aria-label={label} title={label} onChange={() => undefined} onClick={(event) => onToggle(event.shiftKey)} />
      <span className="tick-box-mark" aria-hidden="true">
        {mixed ? <Minus size={16} strokeWidth={3} /> : checked ? <Check size={16} strokeWidth={3} /> : null}
      </span>
    </span>
  );
}
