// ./src/components/shell/ViewSwitch.tsx
/**
 * A segmented control that switches between the views of one page (Games: On your card | In your folders). It is a real tab list (arrow keys, Home and End
 * move and choose), drawn as one outlined group with the chosen view filled in. `value` may be none of them (the page is showing a task instead): the first
 * view then holds the tab stop, so the keyboard can still reach the control.
 */
import type { ReactNode } from "react";
import { useSlidingThumb } from "../../hooks/useSlidingThumb";

export interface ViewChoice<T extends string> {
  id: T;
  label: string;
  icon?: ReactNode;
}

export function ViewSwitch<T extends string>({ choices, value, onChange, label, idPrefix, panelId }: { choices: Array<ViewChoice<T>>; value: T | null; onChange: (id: T) => void; label: string; idPrefix: string; /** The `id` of the panel the chosen view fills. */ panelId: string }) {
  const stop = value ?? choices[0]?.id;
  const ref = useSlidingThumb<HTMLDivElement>();
  return (
    <div className="view-switch" role="tablist" aria-label={label} ref={ref}>
      {choices.map(({ id, label: text, icon }, index) => (
        <button
          key={id}
          type="button"
          role="tab"
          id={`${idPrefix}-${id}`}
          aria-selected={value === id}
          aria-controls={panelId}
          tabIndex={stop === id ? 0 : -1}
          onClick={() => onChange(id)}
          onKeyDown={(event) => {
            const jump = event.key === "Home" ? 0 : event.key === "End" ? choices.length - 1 : null;
            const step = event.key === "ArrowRight" ? 1 : event.key === "ArrowLeft" ? -1 : 0;
            if (step === 0 && jump === null) return;
            event.preventDefault();
            const next = choices[jump ?? (index + step + choices.length) % choices.length].id;
            onChange(next);
            document.getElementById(`${idPrefix}-${next}`)?.focus();
          }}
        >
          {icon}
          {text}
        </button>
      ))}
    </div>
  );
}
