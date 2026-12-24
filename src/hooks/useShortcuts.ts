// ./src/hooks/useShortcuts.ts
/**
 * One window-level key handler for every shortcut in `SHORTCUTS` (adapted from NXVault). Returns the chords typed so far in a waiting sequence ("g" waiting
 * for its second key) so the screen can show what comes next. Single keys stay out of the way while a person types or any window is open; the palette key
 * is the one exception and works from a text field, but never over a question or a drawer.
 */
import { useEffect, useRef, useState } from "react";
import type { Command } from "../lib/commands";
import type { CommandLayers } from "./useCommandLayers";
import {
  anyWindowOpen,
  isTypingTarget,
  otherWindowOpen,
} from "../lib/pageFocus";
import { SHORTCUTS, chordOf, isMacPlatform, resolveShortcut } from "../lib/shortcuts";

const SEQUENCE_TIMEOUT_MS = 1500;

export function useShortcuts(
  commands: readonly Command[],
  layers: CommandLayers,
  blocked = false,
): string[] {
  const [pending, setPending] = useState<string[]>([]);
  const latest = useRef({ commands, layers, blocked });
  useEffect(() => {
    latest.current = { commands, layers, blocked };
  });

  useEffect(() => {
    const mac = isMacPlatform();
    let history: string[] = [];
    let timer = 0;
    const reset = () => {
      window.clearTimeout(timer);
      if (history.length) {
        history = [];
        setPending([]);
      }
    };

    function onKeyDown(event: KeyboardEvent) {
      if (event.defaultPrevented || event.isComposing) return;
      if (event.key === "Escape") {
        reset();
        return;
      }
      const chord = chordOf(event, mac);
      if (!chord || event.repeat) return;
      const {
        commands: available,
        layers: current,
        blocked: off,
      } = latest.current;
      if (off) {
        reset();
        return;
      }
      const withModifier = chord.startsWith("mod+");
      // A key that does nothing to the text (F5, Look again) works from a field too, so the browser's own reload never gets it.
      const worksInFields = SHORTCUTS.some((entry) => entry.inInput && entry.keys.length === 1 && entry.keys[0] === chord);
      if (isTypingTarget(event.target) && !withModifier && !worksInFields) {
        reset();
        return;
      }
      if (withModifier ? otherWindowOpen() : anyWindowOpen()) {
        reset();
        return;
      }
      const result = resolveShortcut(history, chord);
      if (result.kind === "pending") {
        event.preventDefault();
        window.clearTimeout(timer);
        history = result.prefix;
        setPending(result.prefix);
        timer = window.setTimeout(reset, SEQUENCE_TIMEOUT_MS);
        return;
      }
      reset();
      if (result.kind !== "run") return;
      const command = available.find(
        (candidate) => candidate.id === result.shortcut.command,
      );
      if (!command?.enabled) return;
      event.preventDefault();
      // The palette key opens the palette, and closes it again when it is already open.
      if (command.id === "palette.open" && current.paletteOpen)
        current.closePalette();
      else command.run();
    }

    window.addEventListener("keydown", onKeyDown, true);
    return () => {
      window.removeEventListener("keydown", onKeyDown, true);
      window.clearTimeout(timer);
    };
  }, []);

  return pending;
}
