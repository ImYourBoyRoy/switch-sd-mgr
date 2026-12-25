// ./src/components/kit/Settings.tsx
/**
 * The pieces of Settings and Help: a grouped card for Help (an icon, a title, one line of what it is for, then its rows), a settings group for Settings (a
 * heading and its ruled rows, no box), the section list beside it, a row (a label and a hint on the left, the control on the same row on the right) and
 * the theme choice (System, Light, Dark as one small segmented control).
 */
import { useEffect, useId, useState } from "react";
import type { ReactNode } from "react";
import { Monitor, Moon, Sun } from "lucide-react";
import type { LucideIcon } from "lucide-react";
import { t } from "../../i18n";
import type { ThemeChoice } from "../../theme";
import { IconTile } from "./Care";
import { Segmented } from "./Segmented";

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

/** One group of Settings: a heading and its rows, on hairlines. No box, no icon. `id` is the anchor the section list jumps to. */
export function SettingsGroup({ id, title, children }: { id: string; title: string; children: ReactNode }) {
  return (
    <section className="settings-group" id={id} aria-labelledby={`${id}-title`}>
      <h2 id={`${id}-title`}>{title}</h2>
      <div className="settings-group-body">{children}</div>
    </section>
  );
}

/** The list of Settings sections beside the groups on a wide window: plain links that jump to a group, the one in view marked. Hidden when the window is narrow. */
export function SettingsNav({ items }: { items: ReadonlyArray<{ id: string; label: string }> }) {
  const [current, setCurrent] = useState(items[0]?.id ?? "");
  useEffect(() => {
    if (typeof IntersectionObserver === "undefined") return;
    const seen = new Map<string, boolean>();
    const watcher = new IntersectionObserver(
      (entries) => {
        for (const e of entries) seen.set(e.target.id, e.isIntersecting);
        const first = items.find((item) => seen.get(item.id));
        if (first) setCurrent(first.id);
      },
      { rootMargin: "0px 0px -60% 0px" },
    );
    for (const item of items) {
      const node = document.getElementById(item.id);
      if (node) watcher.observe(node);
    }
    return () => watcher.disconnect();
  }, [items]);
  return (
    <nav className="settings-nav" aria-label={t("settings.nav")}>
      <ul>
        {items.map((item) => (
          <li key={item.id}>
            <a
              href={`#${item.id}`}
              aria-current={current === item.id ? "true" : undefined}
              onClick={(event) => {
                event.preventDefault();
                setCurrent(item.id);
                document.getElementById(item.id)?.scrollIntoView?.({ block: "start" });
              }}
            >
              {item.label}
            </a>
          </li>
        ))}
      </ul>
    </nav>
  );
}

const OPTIONS: Array<{ id: ThemeChoice; label: "theme.system" | "theme.light" | "theme.dark"; icon: LucideIcon }> = [
  { id: "system", label: "theme.system", icon: Monitor },
  { id: "light", label: "theme.light", icon: Sun },
  { id: "dark", label: "theme.dark", icon: Moon },
];

/** The theme as one segmented choice on the row's own line. "Match my computer" follows the computer's light or dark setting. */
export function ThemePicker({ choice, onChange }: { choice: ThemeChoice; onChange: (choice: ThemeChoice) => void }) {
  return (
    <Segmented role="radiogroup" aria-label={t("a11y.themeToggle")}>
      {OPTIONS.map(({ id, label, icon: Icon }) => (
        <button key={id} type="button" role="radio" aria-checked={choice === id} onClick={() => onChange(id)}>
          <Icon size={16} aria-hidden="true" />
          {t(label)}
        </button>
      ))}
    </Segmented>
  );
}
