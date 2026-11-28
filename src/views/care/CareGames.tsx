// ./src/views/care/CareGames.tsx
/**
 * The Games line of My SD: what the game library holds, and, only when the person asks, how this card compares with it (that comparison reads
 * the card's game list, which takes a while, so it is never started by opening the page). It links to the screens that do the work.
 */
import { useEffect, useState } from "react";
import { t } from "../../i18n";
import { toUiError, useGamesApi } from "../../api/gamesApi";
import type { LibraryFolders, LibraryList } from "../../api/types";
import { InlineLoader } from "../../components/kit";
import { GroupTitle } from "./CareRows";

export function GamesGroup({ cardRef, cardId, openGames, openLibrary }: { cardRef: string; cardId: string; openGames: () => void; openLibrary: () => void }) {
  const api = useGamesApi();
  const [folders, setFolders] = useState<LibraryFolders | null>(null);
  const [compare, setCompare] = useState<LibraryList | null>(null);
  const [comparing, setComparing] = useState(false);
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    let live = true;
    setCompare(null);
    api.libraryFolders().then(
      (found) => live && setFolders(found),
      () => live && setFolders(null),
    );
    return () => {
      live = false;
    };
  }, [api, cardRef]);
  const run = () => {
    setComparing(true);
    setFailed(false);
    api.libraryList({ query: "", filters: [], sort: "name", group: "none", cardId }).then(
      (list) => {
        setCompare(list);
        setComparing(false);
      },
      (raw) => {
        toUiError(raw);
        setFailed(true);
        setComparing(false);
      },
    );
  };
  const enabled = folders?.folders.filter((f) => f.enabled) ?? [];
  let line: string;
  if (compare) {
    const updates = compare.counts.update_ready ?? 0;
    const extras = compare.counts.extras_ready ?? 0;
    line = updates + extras === 0 ? t("care.games.complete") : t("care.games.ready", { updates, extras });
  } else if (folders === null) line = t("care.games.checking");
  else if (enabled.length === 0) line = t("care.games.noFolders");
  else if (folders.packages === 0) line = t("care.games.notScanned");
  else line = t("care.games.library", { count: folders.packages, folders: enabled.length });
  return (
    <section className="care-group" aria-labelledby="care-games-title">
      <GroupTitle title={t("care.group.games")} />
      <h3 className="sr-only" id="care-games-title">
        {t("care.group.games")}
      </h3>
      <div className="care-line">
        <p>{failed ? t("care.games.failed") : line}</p>
        <span className="care-line-actions">
          {comparing ? <InlineLoader label={t("care.games.comparing")} size="sm" /> : null}
          {enabled.length > 0 && !compare && !comparing ? (
            <button type="button" className="btn-secondary" onClick={run}>
              {t("care.games.compare")}
            </button>
          ) : null}
          <button type="button" className="btn-secondary" onClick={enabled.length === 0 ? openLibrary : openGames}>
            {enabled.length === 0 ? t("care.games.addFolder") : t("care.games.see")}
          </button>
        </span>
      </div>
    </section>
  );
}
