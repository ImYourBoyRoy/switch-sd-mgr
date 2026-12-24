// ./src/components/shell/StatusBar.tsx
/**
 * The bar at the bottom of the window: which card is chosen and how much room it has, when it was last read, whether the online sources were asked, and what
 * is going on in the background (the waiting list, the game names list). Its middle is the activity area: the loading strip of whatever is being read draws
 * there (a portal), so reading never moves the page. Everything it says comes from what the app already holds; it asks the engine for nothing.
 */
import { useEffect, useState } from "react";
import { HardDrive, Lock } from "lucide-react";
import { t } from "../../i18n";
import { useDataStore } from "../../api/gamesApi";
import { useGames } from "../../views/games/GamesContext";
import { newestLook, statusFacts } from "./statusModel";

export function StatusBar({ waiting, activityRef }: { waiting: number; activityRef: (element: HTMLElement | null) => void }) {
  const { card, namesDbBusy } = useGames();
  const store = useDataStore();
  const [now, setNow] = useState(() => Date.now());
  // The ages count up while the window is open; a look arriving or being forgotten redraws the bar at once.
  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), 30_000);
    const stop = store?.subscribe((event) => {
      if (event.slices === undefined || event.slices.includes("care")) setNow(Date.now());
    });
    return () => {
      window.clearInterval(timer);
      stop?.();
    };
  }, [store]);
  const facts = statusFacts({ card, look: newestLook(store, card?.label ?? null), now, waiting, namesBusy: namesDbBusy });
  return (
    <footer className="status-bar" aria-label={t("shell.status.label")}>
      <span className="status-item status-card" data-lookonly={facts.card?.lookOnly ? "true" : undefined}>
        {facts.card?.lookOnly ? <Lock size={14} aria-hidden="true" /> : <HardDrive size={14} aria-hidden="true" />}
        <strong>{facts.card ? facts.card.name : t("shell.status.noCard")}</strong>
        {facts.card?.space ? <span className="status-space num">{facts.card.space}</span> : null}
      </span>
      {facts.card ? (
        <>
          <span className="status-item status-quiet">{facts.read}</span>
          {facts.online ? (
            <span className="status-item status-quiet status-online" data-tone={facts.online.tone}>
              <span className="status-dot" aria-hidden="true" />
              {facts.online.text}
            </span>
          ) : null}
        </>
      ) : null}
      <div className="status-activity" ref={activityRef} />
      <span className="status-item status-end" data-busy={facts.background.length > 0 ? "true" : undefined} role="status" title={facts.background.length === 0 ? t("shell.status.nothing") : undefined}>
        {facts.background.length > 0 ? facts.background.join(" · ") : t("shell.status.ready")}
      </span>
    </footer>
  );
}
