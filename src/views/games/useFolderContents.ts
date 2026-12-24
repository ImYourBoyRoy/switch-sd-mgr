// ./src/views/games/useFolderContents.ts
/**
 * What the Contents window shows: one games folder's list from the saved index (the engine filters, searches, sorts and pages it), a page at a time.
 * A new filter, search or sort starts again from the first page; "Show the next" adds the next page to what is there. Answers that arrive late
 * (an older search) are dropped, so the list never shows a result for words that are no longer typed.
 */
import { useCallback, useEffect, useRef, useState } from "react";
import { toUiError, useGamesApi } from "../../api/gamesApi";
import type { FolderContentCounts, FolderContentFilter, FolderContentRow, FolderContentSort, FolderContents, UiError } from "../../api/types";
import { CONTENT_PAGE } from "./folderContentsModel";

export interface FolderContentsState {
  /** The last answer without its rows: the folder as the manager row shows it, the totals, and how many rows match. Null before the first answer. */
  view: Omit<FolderContents, "rows"> | null;
  rows: FolderContentRow[];
  counts: FolderContentCounts | null;
  loading: boolean;
  loadingMore: boolean;
  error: UiError | null;
  filter: FolderContentFilter;
  setFilter: (value: FolderContentFilter) => void;
  query: string;
  setQuery: (value: string) => void;
  sort: FolderContentSort;
  setSort: (value: FolderContentSort) => void;
  /** Rows still to come for the present filter and words. */
  remaining: number;
  more: () => void;
  /** Asks again from the first page (Try again). */
  reload: () => void;
}

export function useFolderContents(label: string): FolderContentsState {
  const api = useGamesApi();
  const [filter, setFilter] = useState<FolderContentFilter>("all");
  const [query, setQuery] = useState("");
  const [sort, setSort] = useState<FolderContentSort>("name");
  const [view, setView] = useState<Omit<FolderContents, "rows"> | null>(null);
  const [rows, setRows] = useState<FolderContentRow[]>([]);
  const [loading, setLoading] = useState(true);
  const [loadingMore, setLoadingMore] = useState(false);
  const [error, setError] = useState<UiError | null>(null);
  const [again, setAgain] = useState(0);
  const run = useRef(0);

  useEffect(() => {
    const mine = (run.current += 1);
    const read = api.libraryFolderContents;
    if (!read) {
      setLoading(false);
      setError({ kind: "unsupported" });
      return;
    }
    setLoading(true);
    const timer = window.setTimeout(
      () => {
        read
          .call(api, { folder: label, filter, query: query.trim(), sort, offset: 0, limit: CONTENT_PAGE })
          .then(
            ({ rows: first, ...rest }) => {
              if (mine !== run.current) return;
              setView(rest);
              setRows(first);
              setError(null);
            },
            (raw) => mine === run.current && setError(toUiError(raw)),
          )
          .finally(() => mine === run.current && setLoading(false));
      },
      query.trim() === "" ? 0 : 150,
    );
    return () => window.clearTimeout(timer);
  }, [api, label, filter, query, sort, again]);

  const more = useCallback(() => {
    const read = api.libraryFolderContents;
    if (!read || !view || loadingMore) return;
    const mine = run.current;
    setLoadingMore(true);
    read
      .call(api, { folder: label, filter, query: query.trim(), sort, offset: rows.length, limit: CONTENT_PAGE })
      .then(
        ({ rows: next }) => {
          if (mine === run.current) setRows((current) => [...current, ...next]);
        },
        (raw) => mine === run.current && setError(toUiError(raw)),
      )
      .finally(() => setLoadingMore(false));
  }, [api, label, filter, query, sort, rows.length, view, loadingMore]);

  return {
    view,
    rows,
    counts: view?.counts ?? null,
    loading,
    loadingMore,
    error,
    filter,
    setFilter,
    query,
    setQuery,
    sort,
    setSort,
    remaining: view ? Math.max(0, view.matched - rows.length) : 0,
    more,
    reload: () => setAgain((n) => n + 1),
  };
}
