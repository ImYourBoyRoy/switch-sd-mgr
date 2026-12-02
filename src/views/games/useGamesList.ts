// ./src/views/games/useGamesList.ts
/**
 * The games of the chosen card, arriving in stages. The rows appear as soon as the console's list is read (a stand-in name and a plain cover),
 * fill in as each game's name, maker, version and picture are read, and are replaced by the engine's final list at the end. A row that was
 * on screen never goes back to a placeholder; the counts in the header follow the engine's own counts while it works.
 */
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { toUiError, useGamesApi } from "../../api/gamesApi";
import { EMPTY_STREAM, foldGameEvent, settle, streamGames } from "../../api/gameStream";
import type { GameStream } from "../../api/gameStream";
import type { Game, UiError } from "../../api/types";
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
  const { card, version, namesVersion } = useGames();
  const cardId = card?.id ?? null;
  const [stream, setStream] = useState<GameStream>(EMPTY_STREAM);
  const [finalGames, setFinal] = useState<Game[] | null>(null);
  const [error, setError] = useState<UiError | null>(null);
  const [tick, setTick] = useState(0);
  const [icons, setIcons] = useState<Record<string, string>>({});
  const streamRef = useRef(stream);
  streamRef.current = stream;
  const requested = useRef(new Set<string>());

  useEffect(() => {
    if (!cardId) {
      setFinal(null);
      return;
    }
    let live = true;
    setStream(EMPTY_STREAM);
    setError(null);
    // A reload keeps what is on screen until the new answer is in (no flash back to placeholders).
    api
      .listGames(cardId, (event) => {
        if (live) setStream((current) => foldGameEvent(current, event));
      })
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
  }, [api, cardId, version, namesVersion, tick]);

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
  const reload = useCallback(() => setTick((n) => n + 1), []);
  return { games, final: finalGames !== null, loading: games === null && error === null, stream, error, reload };
}
