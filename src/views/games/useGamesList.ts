// ./src/views/games/useGamesList.ts
/**
 * The games of the chosen card, arriving in stages. The rows appear as soon as the console's list is read (a stand-in name and a plain cover),
 * fill in as each game's name, maker, version and picture are read, and are replaced by the engine's final list at the end. A row that was
 * on screen never goes back to a placeholder; the counts in the header follow the engine's own counts while it works.
 * The list is read once and kept by the shared store: switching to another screen or tab and back draws it at once and asks the engine nothing. It is read again only
 * by `reload` (the person's own button), a change to the games, the names list changing, or the card being plugged or unplugged.
 */
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { toUiError, useGamesApi, useReadControls } from "../../api/gamesApi";
import { EMPTY_STREAM, foldGameEvent, settle, streamGames } from "../../api/gameStream";
import type { GameStream } from "../../api/gameStream";
import type { Game, JobProgress, UiError } from "../../api/types";
import { useGames } from "./GamesContext";

export interface GamesList {
  /** The games to draw: streamed rows while the read goes on, the final list after. Null until the first row (or the answer) exists. */
  games: Game[] | null;
  /** The engine's final answer is in. */
  final: boolean;
  /** Nothing to draw yet. */
  loading: boolean;
  stream: GameStream;
  error: UiError | null;
  reload: () => void;
}

export function useGamesList(): GamesList {
  const api = useGamesApi();
  const { peek, fresh } = useReadControls();
  const { card, version, namesVersion } = useGames();
  const cardId = card?.id ?? null;
  const [stream, setStream] = useState<GameStream>(EMPTY_STREAM);
  const [finalGames, setFinal] = useState<Game[] | null>(() => (cardId ? (peek(() => api.listGames(cardId)) ?? null) : null));
  const [error, setError] = useState<UiError | null>(null);
  const [tick, setTick] = useState(0);
  const [icons, setIcons] = useState<Record<string, string>>({});
  const streamRef = useRef(stream);
  streamRef.current = stream;
  const requested = useRef(new Set<string>());
  /** The person pressed a button that means "look again": the next read skips what is stored. */
  const again = useRef(false);

  useEffect(() => {
    if (!cardId) {
      setFinal(null);
      return;
    }
    let live = true;
    const forced = again.current;
    again.current = false;
    const stored = forced ? undefined : peek(() => api.listGames(cardId));
    if (stored !== undefined) {
      setStream(EMPTY_STREAM);
      setError(null);
      setFinal(stored);
      return;
    }
    setStream(EMPTY_STREAM);
    setError(null);
    const onEvent = (event: JobProgress) => {
      if (live) setStream((current) => foldGameEvent(current, event));
    };
    // A reload keeps what is on screen until the new answer is in (no flash back to placeholders).
    (forced ? fresh(() => api.listGames(cardId, onEvent)) : api.listGames(cardId, onEvent))
      .then(
        (games) => {
          if (!live) return;
          setFinal(settle(streamRef.current, games));
        },
        (raw) => {
          if (live) setError(toUiError(raw));
        },
      );
    return () => {
      live = false;
    };
  }, [api, peek, fresh, cardId, version, namesVersion, tick]);

  // The pictures of the rows read so far (each picture is asked for once).
  useEffect(() => {
    for (const row of Object.values(stream.rows)) {
      if (!row.iconPath || requested.current.has(row.iconPath)) continue;
      const path = row.iconPath;
      requested.current.add(path);
      void api.libraryIcon(path).then((url) => url && setIcons((current) => ({ ...current, [path]: url })), () => undefined);
    }
  }, [api, stream.rows]);

  const streamed = useMemo(() => streamGames(stream, (path) => icons[path] || undefined), [stream, icons]);
  const games = finalGames ?? (streamed.length > 0 ? streamed : null);
  const reload = useCallback(() => {
    again.current = true;
    setTick((n) => n + 1);
  }, []);
  return { games, final: finalGames !== null, loading: games === null && error === null, stream, error, reload };
}
