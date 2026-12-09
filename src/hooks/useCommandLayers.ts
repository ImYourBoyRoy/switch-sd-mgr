// ./src/hooks/useCommandLayers.ts
/** The two keyboard layers: whether the command palette and the shortcut help are open (never both), and the recent palette entries. */
import { useCallback, useMemo, useState } from "react";
import { loadRecents, pushRecent } from "../lib/recents";

export function useCommandLayers() {
  const [paletteOpen, setPaletteOpen] = useState(false);
  const [helpOpen, setHelpOpen] = useState(false);
  const [recents, setRecents] = useState<string[]>(loadRecents);
  const closePalette = useCallback(() => setPaletteOpen(false), []);
  const closeHelp = useCallback(() => setHelpOpen(false), []);
  const openPalette = useCallback(() => {
    setHelpOpen(false);
    setPaletteOpen(true);
  }, []);
  const openHelp = useCallback(() => {
    setPaletteOpen(false);
    setHelpOpen(true);
  }, []);
  const remember = useCallback(
    (id: string) => setRecents((current) => pushRecent(current, id)),
    [],
  );
  return useMemo(
    () => ({
      paletteOpen,
      helpOpen,
      recents,
      openPalette,
      closePalette,
      openHelp,
      closeHelp,
      remember,
    }),
    [
      paletteOpen,
      helpOpen,
      recents,
      openPalette,
      closePalette,
      openHelp,
      closeHelp,
      remember,
    ],
  );
}

export type CommandLayers = ReturnType<typeof useCommandLayers>;
