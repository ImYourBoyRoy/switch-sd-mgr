// ./src/components/kit/Wizard.tsx
/**
 * Stepper header for guided flows. The body and the footer buttons are owned by the flow itself.
 *
 * A finished step can be a button that goes back to it (`onSelect`), and can say in a few words what was decided there (`hint`: "2 folders", "5 games").
 * `current` may be `COMPLETE` once the whole flow is finished: every step then shows as done.
 */
import { Check } from "lucide-react";

export interface WizardStep {
  id: string;
  label: string;
  /** What was decided on this step, shown quietly under its name once it is behind the person. */
  hint?: string;
}

/** Pass as `current` when the flow has finished: every step is done and none is current. */
export const COMPLETE = "__complete__";

export interface StepperProps {
  steps: WizardStep[];
  current: string;
  label: string;
  /** Makes the steps behind the current one buttons that go back to them. Leave out when going back is not possible (a job is running). */
  onSelect?: (id: string) => void;
}

export function Stepper({ steps, current, label, onSelect }: StepperProps) {
  const index = current === COMPLETE ? steps.length : steps.findIndex((s) => s.id === current);
  return (
    <nav aria-label={label}>
      <ol className="wizard-steps">
        {steps.map((step, i) => {
          const state = i < index ? "done" : i === index ? "current" : "todo";
          const inner = (
            <>
              <span className="wizard-num" aria-hidden="true">
                {i < index ? <Check size={13} /> : i + 1}
              </span>
              <span className="wizard-step-text">
                <span className="wizard-step-label">{step.label}</span>
                {step.hint && state === "done" ? <small className="wizard-step-hint">{step.hint}</small> : null}
              </span>
            </>
          );
          const back = onSelect !== undefined && state === "done";
          return (
            <li key={step.id} className="wizard-step" data-state={state} aria-current={i === index ? "step" : undefined}>
              {back ? (
                <button type="button" className="wizard-step-body wizard-step-back" aria-label={step.hint ? `${step.label}: ${step.hint}` : step.label} onClick={() => onSelect(step.id)}>
                  {inner}
                </button>
              ) : (
                <span className="wizard-step-body">{inner}</span>
              )}
            </li>
          );
        })}
      </ol>
    </nav>
  );
}
