// ./src/components/kit/Settings.tsx
/**
 * The pieces of Settings and Help: a grouped card (an icon, a title, one line of what it is for, then its rows), a row (a label and a hint on the left, the
 * control on the right) and the theme picker (System, Light, Dark as three little previews of the app, so the choice is seen before it is made).
 */
import { useId } from "react";
import type { ReactNode } from "react";
import { Monitor, Moon, Sun } from "lucide-react";
import type { LucideIcon } from "lucide-react";
import { t } from "../../i18n";
import type { ThemeChoice } from "../../theme";
import { IconTile } from "./Care";

export function SettingsCard({ icon, title, help, children, id }: { icon: LucideIcon; title: string; help?: ReactNode; children: ReactNode; id?: string }) {
  const auto = useId();
  const headingId = id ?? auto;
  return (
    <section className="settings-card" aria-labelledby={headingId}>
      <header className="settings-card-head">
        <IconTile icon={icon} tone="accent" />
        <div>
          <h2 id={headingId}>{title}</h2>
          {help ? <p>{help}</p> : null}
        </div>
      </header>
      <div className="settings-card-body">{children}</div>
    </section>
  );
}

/** One setting: its name and hint on the left, what changes it on the right (stacked under it on a narrow screen). */
export function SettingRow({ label, hint, children }: { label?: string; hint?: ReactNode; children?: ReactNode }) {
  return (
    <div className="setting-row">
      {label || hint ? (
        <div className="setting-copy">
          {label ? <p className="setting-label">{label}</p> : null}
          {hint ? <p className="setting-hint">{hint}</p> : null}
        </div>
      ) : null}
      {children ? <div className="setting-control">{children}</div> : null}
    </div>
  );
}

/** A tiny picture of the app: a sidebar, a title bar, a card and a button, drawn in the colours of the palette it sits in. */
function Mini() {
  return (
    <span className="theme-mini" aria-hidden="true">
      <span className="theme-mini-side" />
      <span className="theme-mini-main">
        <span className="theme-mini-title" />
        <span className="theme-mini-card">
          <span className="theme-mini-line" />
          <span className="theme-mini-btn" />
        </span>
      </span>
    </span>
  );
}

const OPTIONS: Array<{ id: ThemeChoice; label: "theme.system" | "theme.light" | "theme.dark"; icon: LucideIcon }> = [
  { id: "system", label: "theme.system", icon: Monitor },
  { id: "light", label: "theme.light", icon: Sun },
  { id: "dark", label: "theme.dark", icon: Moon },
];

/** The theme as a choice of three previews. "Match my computer" shows light and dark split down the middle. */
export function ThemePicker({ choice, onChange }: { choice: ThemeChoice; onChange: (choice: ThemeChoice) => void }) {
  return (
    <div className="theme-picker" role="radiogroup" aria-label={t("a11y.themeToggle")}>
      {OPTIONS.map(({ id, label, icon: Icon }) => (
        <button key={id} type="button" role="radio" aria-checked={choice === id} className="theme-option" onClick={() => onChange(id)}>
          <span className="theme-swatch" data-swatch={id}>
            {id === "system" ? (
              <>
                <span className="theme-half" data-theme-preview="light">
                  <Mini />
                </span>
                <span className="theme-half" data-theme-preview="dark" data-side="right">
                  <Mini />
                </span>
              </>
            ) : (
              <span className="theme-half" data-theme-preview={id}>
                <Mini />
              </span>
            )}
          </span>
          <span className="theme-label">
            <Icon size={16} aria-hidden="true" />
            {t(label)}
          </span>
        </button>
      ))}
    </div>
  );
}
