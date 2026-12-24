// ./src/views/games/useQueueCount.ts
/**
 * How many jobs wait in the waiting list that are not finished (the sidebar shows the entry only when there are some, because the app has no screen
 * that adds a job: they come from the command line or an assistant). Reading the list is cheap and changes nothing; it is read on start, after any
 * applied change and whenever the person moves to another screen; the shared store answers the screen moves for two minutes, so a walk through the app costs one small read at most.
 */
import { useEffect, useState } from "react";
import { useGamesApi } from "../../api/gamesApi";
import { useGames } from "./GamesContext";

export function useQueueCount(screen: string): number {
  const api = useGamesApi();
  const { version } = useGames();
  const [count, setCount] = useState(0);
  useEffect(() => {
    let live = true;
    api.listQueue().then(
      (list) => live && setCount(list.filter((entry) => entry.state !== "done").length),
      () => live && setCount(0),
    );
    return () => {
      live = false;
    };
  }, [api, version, screen]);
  return count;
}
