// ./src/components/kit/SpaceCheck.tsx
/**
 * The space check shown BEFORE anything is installed (or copied): a bar of what is needed against what is free,
 * the part that does not fit in red (never colour alone: the words say it too), and what to leave out, with one
 * click. When the free space is unknown there is no bar and nothing is blocked.
 */
import { AlertTriangle, CheckCircle2 } from "lucide-react";
import { t } from "../../i18n";
import { formatBytes } from "../../api/format";
import type { SpaceCheck as SpaceCheckValue } from "../../api/types";

export function SpaceCheckBar({ check, onDeselect, variant = "install" }: { check: SpaceCheckValue; onDeselect?: (ids: string[]) => void; variant?: "install" | "export" }) {
  if (check.freeBytes === null) return null;
  const total = Math.max(check.neededBytes, check.freeBytes, 1);
  const usedPart = Math.min(check.neededBytes, check.freeBytes);
  const over = check.overByBytes;
  const pct = (bytes: number) => `${(bytes / total) * 100}%`;
  const spare = Math.max(0, check.freeBytes - check.neededBytes);
  const label = t("space.label", { needed: formatBytes(check.neededBytes), free: formatBytes(check.freeBytes) });
  const names = check.suggestions.map((s) => s.name).join(", ");
  return (
    <section className="space-check" data-fits={check.fits ? "true" : "false"} aria-label={t("space.title")} aria-live="polite">
      <div className="space-bar" role="img" aria-label={check.fits ? label : `${label} ${t("space.over", { size: formatBytes(over) })}`}>
        <span data-part="used" style={{ width: pct(usedPart) }} />
        {over > 0 ? <span data-part="over" style={{ width: pct(over) }} /> : null}
      </div>
      <div className="space-legend">
        <span>{t("space.needed", { size: formatBytes(check.neededBytes) })}</span>
        <span>{t("space.free", { size: formatBytes(check.freeBytes) })}</span>
        {over > 0 ? <span>{t("space.overBy", { size: formatBytes(over) })}</span> : null}
      </div>
      {check.fits ? (
        <p>
          <CheckCircle2 size={16} aria-hidden="true" /> {t(variant === "export" ? "space.export.fits" : "space.fits", { size: formatBytes(spare) })}
        </p>
      ) : (
        <>
          <p role="alert">
            <AlertTriangle size={16} aria-hidden="true" /> {t(variant === "export" ? "space.export.over" : "space.over", { size: formatBytes(over) })}
          </p>
          {check.suggestions.length > 0 ? (
            <p className="space-suggest">{t("space.suggest", { names })}</p>
          ) : variant === "install" ? (
            <p>{t("space.nothingToLeaveOut")}</p>
          ) : null}
          {check.suggestions.length > 0 && onDeselect ? (
            <div>
              <button type="button" className="btn-secondary" onClick={() => onDeselect(check.suggestions.map((s) => s.id))}>
                {t("space.deselect")}
              </button>
            </div>
          ) : null}
        </>
      )}
    </section>
  );
}
