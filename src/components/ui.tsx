// ./src/components/ui.tsx
/** Shared page chrome: the page header, the theme choice and the path value. */
import { createContext, useContext } from "react";
import type { ReactNode } from "react";
import { Monitor, Moon, Sun } from "lucide-react";
import { t } from "../i18n";
import type { ThemeChoice } from "../theme";
import { PageBar } from "./shell/PageBar";
import { Segmented } from "./kit/Segmented";

/** Light, dark, or follow the computer (the default): three choices that share one edge. */
export function ThemeChoiceControl({ choice, onChange }: { choice: ThemeChoice; onChange: (choice: ThemeChoice) => void }) {
  const options: Array<{ id: ThemeChoice; label: string; icon: ReactNode }> = [
    { id: "system", label: t("theme.system"), icon: <Monitor size={16} aria-hidden="true" /> },
    { id: "light", label: t("theme.light"), icon: <Sun size={16} aria-hidden="true" /> },
    { id: "dark", label: t("theme.dark"), icon: <Moon size={16} aria-hidden="true" /> },
  ];
  return (
    <Segmented role="radiogroup" aria-label={t("a11y.themeToggle")}>
      {options.map((o) => (
        <button key={o.id} type="button" role="radio" aria-checked={choice === o.id} onClick={() => onChange(o.id)}>
          {o.icon}
          {o.label}
        </button>
      ))}
    </Segmented>
  );
}

/** The level of a page heading: 1 on a screen of its own, 2 when the screen sits inside a workspace that already has the h1 (Games). */
export const PageHeadingLevel = createContext<1 | 2>(1);

/** Title, one line about the page, and the page's actions: the page bar on a screen of its own, a section head inside a workspace that has the bar. */
export function PageHeader({
  title,
  subtitle,
  actions,
}: {
  title: string;
  subtitle: string;
  actions?: ReactNode;
}) {
  if (useContext(PageHeadingLevel) === 1) return <PageBar title={title} context={subtitle} actions={actions} />;
  return (
    <header className="page-header">
      <div className="page-header-copy">
        <h2>{title}</h2>
        <p className="subtitle">{subtitle}</p>
      </div>
      {actions ? <div className="page-header-actions">{actions}</div> : null}
    </header>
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
