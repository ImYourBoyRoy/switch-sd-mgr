// ./src/components/palette/ShortcutLayer.tsx
/** The keyboard layer, mounted once by the shell: installs the shortcuts, shows the palette and the help window when open, and the "g then ..." hint. */
import { t } from "../../i18n";
import type { Command } from "../../lib/commands";
import {
  describeKeys,
  isMacPlatform,
  shortcutsAfter,
} from "../../lib/shortcuts";
import type { CommandLayers } from "../../hooks/useCommandLayers";
import { useShortcuts } from "../../hooks/useShortcuts";
import { CommandPalette } from "./CommandPalette";
import { ShortcutHelp } from "./ShortcutHelp";

export function ShortcutLayer({
  commands,
  layers,
  blocked,
}: {
  commands: readonly Command[];
  layers: CommandLayers;
  blocked: boolean;
}) {
  const pending = useShortcuts(commands, layers, blocked);
  const next = pending.length > 0 ? shortcutsAfter(pending) : [];
  const mac = isMacPlatform();
  return (
    <>
      {layers.paletteOpen ? (
        <CommandPalette commands={commands} layers={layers} />
      ) : null}
      {layers.helpOpen ? <ShortcutHelp layers={layers} /> : null}
      {next.length > 0 ? (
        <div className="shortcut-hint" role="status" aria-live="polite">
          <strong>
            {t("keys.hint.waiting", {
              keys: describeKeys(pending, mac).flat().join(" "),
            })}
          </strong>
          {next.map((shortcut) => (
            <span key={shortcut.id}>
              <kbd>
                {describeKeys(shortcut.keys.slice(pending.length), mac)
                  .flat()
                  .join("")}
              </kbd>{" "}
              {t(shortcut.label)}
            </span>
          ))}
        </div>
      ) : null}
    </>
  );
}
