// ./src/lib/nativeKeys.ts
/** The shortcut written next to the control it triggers: "Look again (F5)". Read from the one registry, so a hint can never name a key that does something else. */
import { t } from "../i18n";
import { describeKeysText, isMacPlatform, SHORTCUTS } from "./shortcuts";

/** "Ctrl+K", "G then H" for a shortcut of the registry (by its id), or "" when there is none. */
export function shortcutText(id: string): string {
  const shortcut = SHORTCUTS.find((entry) => entry.id === id);
  return shortcut ? describeKeysText(shortcut.keys, isMacPlatform(), t("keys.then")) : "";
}

/** A tooltip: the control's words with its shortcut in brackets. Just the words when the shortcut is not known. */
export function withShortcut(label: string, id: string): string {
  const keys = shortcutText(id);
  return keys ? `${label} (${keys})` : label;
}
