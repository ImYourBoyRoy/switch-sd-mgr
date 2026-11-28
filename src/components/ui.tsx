// ./src/components/ui.tsx
/** Shared visual primitives used by the desktop dashboard and feature views. */
import type { ReactNode } from "react";
import { Monitor, Moon, Sun } from "lucide-react";
import { t } from "../i18n";
import type { ThemeChoice } from "../theme";

export function StatCard({
  label,
  value,
  hint,
}: {
  label: string;
  value: number;
  hint: string;
}) {
  return (
    <div className="stat-item">
      <span className="stat-label">{label}</span>
      <strong className="stat-value">{value}</strong>
      <small>{hint}</small>
    </div>
  );
}

/** Light, dark, or follow the computer (the default): three choices that share one edge. */
export function ThemeChoiceControl({ choice, onChange }: { choice: ThemeChoice; onChange: (choice: ThemeChoice) => void }) {
  const options: Array<{ id: ThemeChoice; label: string; icon: ReactNode }> = [
    { id: "system", label: t("theme.system"), icon: <Monitor size={16} aria-hidden="true" /> },
    { id: "light", label: t("theme.light"), icon: <Sun size={16} aria-hidden="true" /> },
    { id: "dark", label: t("theme.dark"), icon: <Moon size={16} aria-hidden="true" /> },
  ];
  return (
    <div className="segmented" role="radiogroup" aria-label={t("a11y.themeToggle")}>
      {options.map((o) => (
        <button key={o.id} type="button" role="radio" aria-checked={choice === o.id} onClick={() => onChange(o.id)}>
          {o.icon}
          {o.label}
        </button>
      ))}
    </div>
  );
}

/** Title, one muted line, and the primary action on the right. A heading is text, not a box. */
export function PageHeader({
  title,
  subtitle,
  actions,
}: {
  title: string;
  subtitle: string;
  actions?: ReactNode;
}) {
  return (
    <header className="page-header">
      <div className="page-header-copy">
        <h1>{title}</h1>
        <p className="subtitle">{subtitle}</p>
      </div>
      {actions ? <div className="page-header-actions">{actions}</div> : null}
    </header>
  );
}

export function EmptyStateCard({
  title,
  description,
  actions,
}: {
  title: string;
  description: string;
  actions?: ReactNode;
}) {
  return (
    <div className="empty-state-card">
      <div className="empty-state-copy">
        <h2>{title}</h2>
        <p>{description}</p>
      </div>
      {actions ? <div className="empty-state-actions">{actions}</div> : null}
    </div>
  );
}

export function compactPath(value: string, keep = 52) {
  if (!value || value.length <= keep) {
    return value;
  }

  const normalized = value.replace(/\//g, "\\");
  const segments = normalized.split("\\").filter(Boolean);
  if (segments.length <= 3) {
    return `${normalized.slice(0, keep - 1)}…`;
  }

  const first = segments.slice(0, 2).join("\\");
  const last = segments.slice(-2).join("\\");
  const candidate = `${first}\\…\\${last}`;
  if (candidate.length <= keep + 6) {
    return candidate;
  }
  return `${normalized.slice(0, Math.max(keep - 1, 12))}…`;
}

export function PathValue({
  path,
  subtle,
}: {
  path: string;
  subtle?: boolean;
}) {
  return (
    <code className={`path-value ${subtle ? "subtle" : ""}`} title={path}>
      {compactPath(path)}
    </code>
  );
}

export function ProgressPanel({
  isUpdating,
  isSearching,
  progress,
}: {
  isUpdating: boolean;
  isSearching: boolean;
  progress: {
    stage: string;
    message: string;
    source_id?: string;
    current?: number;
    total?: number;
  } | null;
}) {
  if (!isUpdating && !isSearching) return null;

  const current = progress?.current ?? 0;
  const total = progress?.total ?? 0;
  const percent = total > 0 ? Math.round((current / total) * 100) : 0;
  const stageLabel = progress?.stage === "post_install" ? t("progress.panel.post") : isUpdating ? t("progress.panel.install") : t("progress.panel.scan");
  const statusMessage = progress?.message || (isUpdating ? t("progress.panel.preparing") : t("progress.panel.starting"));

  return (
    <section className="progress-panel" aria-live="polite" aria-busy="true">
      <div className="progress-panel-header">
        <h2 className="job-title">{stageLabel}</h2>
        {total > 0 ? (
          <span className="num">
            {current} / {total} · {percent}%
          </span>
        ) : null}
      </div>
      {total > 0 ? (
        <div className="progress-bar-container" role="progressbar" aria-label={stageLabel} aria-valuemin={0} aria-valuemax={100} aria-valuenow={percent}>
          <div className="progress-bar-fill" style={{ width: `${percent}%` }} />
        </div>
      ) : null}
      <small>{statusMessage}</small>
    </section>
  );
}
