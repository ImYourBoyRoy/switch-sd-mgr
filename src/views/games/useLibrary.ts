// ./src/views/games/useLibrary.ts
/**
 * The state both library screens share: the folder list (with the counts the engine's saved index holds, so they are right before any scan has
 * run in this session) and the scan (one at a time, with the progress the loading scene shows, a safe Stop and the engine's summary).
 * Changing the folders (add, pause, remove) goes through one place so every screen sees the same list.
 */
import { useCallback, useEffect, useRef, useState } from "react";
import { toUiError, useGamesApi, useReadControls } from "../../api/gamesApi";
import type { JobProgress, LibraryFolderEdit, LibraryFolders, LibraryScanSummary, FolderPurpose, UiError } from "../../api/types";
import { chooseFolder } from "../../api/folderPicker";

export function useLibraryFolders() {
  const api = useGamesApi();
  const { peek } = useReadControls();
  // The folder list is kept by the shared store (a folder edit and a look-through forget it): a screen opened again draws it at once and asks nothing.
  const [data, setData] = useState<LibraryFolders | null>(() => peek(() => api.libraryFolders()) ?? null);
  const [error, setError] = useState<UiError | null>(null);
  const alive = useRef(true);
  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);
  const reload = useCallback(async () => {
    try {
      const next = await api.libraryFolders();
      if (alive.current) {
        setData(next);
        setError(null);
      }
      return next;
    } catch (raw) {
      if (alive.current) setError(toUiError(raw));
      return null;
    }
  }, [api]);
  useEffect(() => {
    void reload();
  }, [reload]);

  const edits = (folders: LibraryFolders): LibraryFolderEdit[] => folders.folders.map((f) => ({ label: f.label, path: f.path, purpose: f.purpose, enabled: f.enabled, priority: f.priority }));
  const save = useCallback(
    async (change: (current: LibraryFolderEdit[]) => LibraryFolderEdit[]) => {
      const current = data ?? (await api.libraryFolders());
      try {
        const next = await api.saveLibraryFolders(change(edits(current)));
        if (alive.current) {
          setData(next);
          setError(null);
        }
        return next;
      } catch (raw) {
        if (alive.current) setError(toUiError(raw));
        return null;
      }
    },
    [api, data],
  );

  /** Asks for a folder and adds it (the label is its name, made unique). Null when the person closes the picker. */
  const add = useCallback(
    async (purpose: FolderPurpose = "games") => {
      const path = await chooseFolder();
      if (!path) return null;
      const base = path.split(/[\\/]/).filter(Boolean).pop() ?? path;
      return save((current) => {
        let label = base;
        for (let n = 2; current.some((f) => f.label.toLowerCase() === label.toLowerCase()); n += 1) label = `${base} ${n}`;
        const priority = current.reduce((most, f) => Math.max(most, f.priority), 0) + 1;
        return [...current, { label, path, purpose, enabled: true, priority }];
      });
    },
    [save],
  );
  const setEnabled = useCallback((label: string, enabled: boolean) => save((current) => current.map((f) => (f.label === label ? { ...f, enabled } : f))), [save]);
  const remove = useCallback((label: string) => save((current) => current.filter((f) => f.label !== label)), [save]);
  return { data, error, reload, add, setEnabled, remove, clearError: () => setError(null) };
}

export function useLibraryScan(onFinished?: (summary: LibraryScanSummary | null) => void) {
  const api = useGamesApi();
  const [scanning, setScanning] = useState(false);
  const [progress, setProgress] = useState<JobProgress | null>(null);
  const [error, setError] = useState<UiError | null>(null);
  const [summary, setSummary] = useState<LibraryScanSummary | null>(null);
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
  const start = useCallback(
    async (rescan = false, folder?: string) => {
      if (running.current) return null;
      running.current = true;
      setScanning(true);
      setError(null);
      setSummary(null);
      let result: LibraryScanSummary | null = null;
      try {
        result = await api.scanLibraryFolders({ rescan, ...(folder ? { folder } : {}) }, (event) => alive.current && setProgress(event));
        if (alive.current) setSummary(result);
      } catch (raw) {
        if (alive.current) setError(toUiError(raw));
      } finally {
        running.current = false;
        if (alive.current) {
          setScanning(false);
          setProgress(null);
        }
        finished.current?.(result);
      }
      return result;
    },
    [api],
  );
  const stop = useCallback(() => void api.cancel(), [api]);
  return { scanning, progress, error, summary, start, stop, clearError: () => setError(null) };
}
