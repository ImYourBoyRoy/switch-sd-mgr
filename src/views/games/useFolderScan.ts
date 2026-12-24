// ./src/views/games/useFolderScan.ts
/**
 * The look-through of the game folders for the Game library screen: the whole library, or one folder by its label (`scanLibraryFolders({ folder })`).
 * One at a time, with the progress the loading scene shows, a safe Stop and the engine's summary. The same as `useLibraryScan` (useLibrary.ts, which the
 * Add games step keeps using) plus the folder, so the folder manager's "Look through this folder" reads only that folder.
 */
import { useCallback, useEffect, useRef, useState } from "react";
import { toUiError, useGamesApi } from "../../api/gamesApi";
import type { JobProgress, LibraryScanSummary, UiError } from "../../api/types";

export function useFolderScan(onFinished?: (summary: LibraryScanSummary | null, folder: string | null) => void) {
  const api = useGamesApi();
  const [scanning, setScanning] = useState(false);
  const [folder, setFolder] = useState<string | null>(null);
  const [progress, setProgress] = useState<JobProgress | null>(null);
  const [error, setError] = useState<UiError | null>(null);
  const running = useRef(false);
  const finished = useRef(onFinished);
  finished.current = onFinished;
  const alive = useRef(true);
  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);
  /** `folder` (a label) looks through only that folder; without it every folder is looked through. */
  const start = useCallback(
    async (rescan = false, only?: string) => {
      if (running.current) return null;
      running.current = true;
      setScanning(true);
      setFolder(only ?? null);
      setError(null);
      let result: LibraryScanSummary | null = null;
      try {
        result = await api.scanLibraryFolders(only ? { rescan, folder: only } : { rescan }, (event) => alive.current && setProgress(event));
      } catch (raw) {
        if (alive.current) setError(toUiError(raw));
      } finally {
        running.current = false;
        if (alive.current) {
          setScanning(false);
          setFolder(null);
          setProgress(null);
        }
        finished.current?.(result, only ?? null);
      }
      return result;
    },
    [api],
  );
  const stop = useCallback(() => void api.cancel(), [api]);
  return { scanning, folder, progress, error, start, stop, clearError: () => setError(null) };
}
