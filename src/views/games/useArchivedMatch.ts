// ./src/views/games/useArchivedMatch.ts
/**
 * What the game folders hold of the archived games, for the whole list at once: ONE call to the game library (every game it holds, compared with the card, so a row says
 * which parts "Add" would bring and how big they are) and ONE to the folders (their state: looked through, reachable). Never one call per game. It reads only: the
 * selections the engine remembers (`librarySelect`) are not touched until the person starts an install. Asked only while `active` (the Archived list is on screen).
 */
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useGamesApi } from "../../api/gamesApi";
import type { Game, JobProgress, LibraryFolders, LibraryGame, LibraryList, UiError } from "../../api/types";
import { folderFacts, matchOf } from "./archivedModel";
import type { ArchivedMatch, FolderFacts } from "./archivedModel";
import { useFolderScan } from "./useFolderScan";

export interface ArchivedMatches {
  state: "idle" | "loading" | "ready" | "error";
  /** The match of every archived game (a `checking` or `unknown` one until the answer is in). */
  matches: ReadonlyMap<string, ArchivedMatch>;
  facts: FolderFacts;
  /** Asks again (after the folders were looked through). */
  reload: () => void;
  /** The existing look-through of the game folders (the same one the Game library runs), then the answer is asked for again. */
  look: () => void;
  scanning: boolean;
  progress: JobProgress | null;
  stop: () => void;
  scanError: UiError | null;
}

/**
 * One question for all of them: the library's games the card does not hold, compared with the card. An archived game is not installed as far as the library is concerned (the
 * console lists it but has no files), so it is among the answers, with the parts "Add" would bring and their size. When the card cannot be read the engine answers without the
 * comparison and the filter would match nothing: then the whole library is asked for instead, and the rows are read by their own numbers.
 */
const NOT_ON_CARD = { query: "", filters: ["not_on_card"], sort: "name", group: "none" } as const;

async function askLibrary(api: ReturnType<typeof useGamesApi>, cardId: string): Promise<LibraryList> {
  const first = await api.libraryList({ ...NOT_ON_CARD, filters: ["not_on_card"], cardId });
  return first.card === undefined ? api.libraryList({ ...NOT_ON_CARD, filters: [], cardId }) : first;
}

export function useArchivedMatch(cardId: string | null, games: readonly Game[], active: boolean): ArchivedMatches {
  const api = useGamesApi();
  const [state, setState] = useState<ArchivedMatches["state"]>("idle");
  const [list, setList] = useState<LibraryList | null>(null);
  const [folders, setFolders] = useState<LibraryFolders | null>(null);
  const [tick, setTick] = useState(0);
  const calls = useRef(0);
  const scan = useFolderScan(() => setTick((n) => n + 1));
  useEffect(() => {
    if (!active || !cardId) return;
    const mine = (calls.current += 1);
    setState("loading");
    Promise.all([askLibrary(api, cardId), api.libraryFolders()]).then(
      ([rows, where]) => {
        if (mine !== calls.current) return;
        setList(rows);
        setFolders(where);
        setState("ready");
      },
      () => mine === calls.current && setState("error"),
    );
  }, [api, active, cardId, tick]);
  const reload = useCallback(() => setTick((n) => n + 1), []);
  const facts = useMemo(() => folderFacts(folders), [folders]);
  const matches = useMemo(() => {
    const out = new Map<string, ArchivedMatch>();
    const byId = new Map<string, LibraryGame>((list?.rows ?? []).map((row) => [row.id.toLowerCase(), row]));
    const truncated = list !== null && list.matched > list.rows.length;
    for (const game of games) {
      if (state === "ready") out.set(game.id, matchOf(game, byId.get(game.id.toLowerCase()), facts, truncated));
      else out.set(game.id, { ...matchOf(game, undefined, facts), kind: state === "error" ? "unknown" : "checking", installable: false });
    }
    return out;
  }, [games, list, facts, state]);
  const { start } = scan;
  const look = useCallback(() => void start(false), [start]);
  return { state, matches, facts, reload, look, scanning: scan.scanning, progress: scan.progress, stop: scan.stop, scanError: scan.error };
}
