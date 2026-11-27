// ./src/components/kit/Wizard.tsx
/** Stepper header for guided flows. The body and the footer buttons are owned by the flow itself. */
import { Check } from "lucide-react";

export interface WizardStep {
  id: string;
  label: string;
}

export function Stepper({ steps, current, label }: { steps: WizardStep[]; current: string; label: string }) {
  const index = steps.findIndex((s) => s.id === current);
  return (
    <nav aria-label={label}>
      <ol className="wizard-steps">
        {steps.map((step, i) => (
          <li key={step.id} className="wizard-step" data-state={i < index ? "done" : i === index ? "current" : "todo"} aria-current={i === index ? "step" : undefined}>
            <span className="wizard-num" aria-hidden="true">
              {i < index ? <Check size={13} /> : i + 1}
            </span>
            {step.label}
          </li>
        ))}
      </ol>
    </nav>
  );
}
