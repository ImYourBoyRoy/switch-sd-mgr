// ./src/components/palette/ShortcutHelp.tsx
/** The keyboard shortcuts window: every shortcut in the registry, with key caps for this computer. Opened with "?" or from the palette. */
import { useId, useRef } from "react";
import { X } from "lucide-react";
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import { useFocusTrap } from "../kit/Dialogs";
import {
  describeKeys,
  describeKeysText,
  isMacPlatform,
  SHORTCUTS,
  type ShortcutGroup,
} from "../../lib/shortcuts";
import type { CommandLayers } from "../../hooks/useCommandLayers";

const GROUPS: { group: ShortcutGroup; title: StringKey }[] = [
  { group: "general", title: "keys.group.general" },
  { group: "lists", title: "keys.group.lists" },
  { group: "goto", title: "keys.group.goto" },
];

export function ShortcutHelp({ layers }: { layers: CommandLayers }) {
  const ref = useRef<HTMLDivElement>(null);
  const titleId = useId();
  const mac = isMacPlatform();
  useFocusTrap(ref, layers.closeHelp);

  return (
    <div
      className="modal-overlay"
      role="presentation"
      onMouseDown={(event) =>
        event.target === event.currentTarget && layers.closeHelp()
      }
    >
      <div
        className="modal shortcut-help"
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        data-layer="help"
        ref={ref}
      >
        <header className="shortcut-help-bar">
          <h2 id={titleId}>{t("keys.title")}</h2>
          <button
            type="button"
            className="btn-ghost icon-only"
            aria-label={t("keys.close")}
            onClick={layers.closeHelp}
          >
            <X size={18} aria-hidden="true" />
          </button>
        </header>
        {GROUPS.map(({ group, title }) => (
          <section key={group} aria-label={t(title)} className="shortcut-group">
            <h3>{t(title)}</h3>
            <dl>
              {SHORTCUTS.filter((shortcut) => shortcut.group === group).map(
                (shortcut) => (
                  <div key={shortcut.id} className="shortcut-row">
                    <dt>{t(shortcut.label)}</dt>
                    <dd
                      aria-label={describeKeysText(
                        shortcut.keys,
                        mac,
                        t("keys.then"),
                      )}
                    >
                      {describeKeys(shortcut.keys, mac).map((chord, index) => (
                        <span key={index} aria-hidden="true">
                          {index > 0 ? <i>{t("keys.then")}</i> : null}
                          {chord.map((cap) => (
                            <kbd key={cap}>{cap}</kbd>
                          ))}
                        </span>
                      ))}
                    </dd>
                  </div>
                ),
              )}
            </dl>
          </section>
        ))}
        <p className="shortcut-note">{t("keys.note")}</p>
        <p className="shortcut-note">{t("keys.lists.note")}</p>
      </div>
    </div>
  );
}
