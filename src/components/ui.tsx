// ./src/components/ui.tsx
/** Shared visual primitives used by the desktop dashboard and feature views. */
import type { ReactNode } from "react";
import { Moon, Sun } from "lucide-react";
import type { ThemeMode } from "../app-types";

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
    <article className="stat-card elevated-card">
      <span>{label}</span>
      <strong>{value}</strong>
      <small>{hint}</small>
    </article>
  );
}

export function ThemeToggle({
  theme,
  onChange,
}: {
  theme: ThemeMode;
  onChange: (theme: ThemeMode) => void;
}) {
  return (
    <div className="theme-toggle" role="tablist" aria-label="Theme selector">
      <button
        className={`theme-option ${theme === "dark" ? "active" : ""}`}
        onClick={() => onChange("dark")}
      >
        <Moon size={16} />
        Dark
      </button>
      <button
        className={`theme-option ${theme === "light" ? "active" : ""}`}
        onClick={() => onChange("light")}
      >
        <Sun size={16} />
        Light
      </button>
    </div>
  );
}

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
    <header className="page-header elevated-card">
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
    <div className="empty-state-card elevated-card">
      <div className="empty-state-copy">
        <strong>{title}</strong>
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
  const stageLabel = progress?.stage === "post_install"
    ? "Running Post-Install Customizations"
    : isUpdating
    ? "Installing & Updating SD Packages"
    : "Scanning Sources & Feeds";
  const statusMessage = progress?.message || (isUpdating ? "Preparing installation queue..." : "Initializing scan...");

  return (
    <div className="progress-panel-card elevated-card shadow-glow-premium bounce-in">
      <div className="progress-panel-header">
        <div className="progress-panel-title-stack">
          <div className="progress-panel-indicator-row">
            <span className="spinner-glow" />
            <h3>{stageLabel}</h3>
          </div>
          <small>{statusMessage}</small>
        </div>
        {total > 0 && (
          <div className="progress-panel-counter">
            <span>{current} / {total}</span>
            <strong>{percent}%</strong>
          </div>
        )}
      </div>
      {total > 0 && (
        <div className="progress-bar-container">
          <div className="progress-bar-fill" style={{ width: `${percent}%` }} />
        </div>
      )}
    </div>
  );
}
