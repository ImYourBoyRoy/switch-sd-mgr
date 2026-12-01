// ./src/components/kit/StatusPill.tsx
/**
 * The status of a thing in two or three words and a mark, never colour alone: "Up to date" (good), "Update ready" (accent: there is something to do, nothing is wrong),
 * "Worth a look" (warn), "Needs you" (danger) and a quiet grey for everything that is only information ("Not on your card", "Not read yet").
 */
import type { ReactNode } from "react";
import { ArrowRight, ArrowUp, Check, CircleAlert, Minus, TriangleAlert } from "lucide-react";
import { t } from "../../i18n";

export type PillTone = "good" | "accent" | "warn" | "danger" | "neutral";

const ICON: Record<PillTone, typeof Check> = { good: Check, accent: ArrowUp, warn: CircleAlert, danger: TriangleAlert, neutral: Minus };

export function StatusPill({ tone = "neutral", icon, children }: { tone?: PillTone; /** Another 14 px icon, or `null` for none. */ icon?: ReactNode | null; children: ReactNode }) {
  const Icon = ICON[tone];
  return (
    <span className="pill" data-tone={tone}>
      {icon === undefined ? <Icon size={14} strokeWidth={2.5} aria-hidden="true" /> : icon}
      {children}
    </span>
  );
}

/** "1.12.1 -> 1.12.2": the two versions side by side with an arrow. The words for a screen reader are "1.12.1 to 1.12.2". */
export function VersionChip({ from, to }: { from: string; to: string }) {
  return (
    <span className="version-chip">
      <span className="sr-only">{t("care.version.change", { from, to })}</span>
      <span aria-hidden="true" className="num">
        {from}
      </span>
      <ArrowRight size={14} strokeWidth={2.5} aria-hidden="true" />
      <span aria-hidden="true" className="num">
        {to}
      </span>
    </span>
  );
}
