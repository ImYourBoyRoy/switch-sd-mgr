// ./src/views/care/CareGames.tsx
/**
 * The Games row of My SD: what the game library holds and, only when the person asks, how this card compares with it (that comparison reads the
 * card's game list, which takes a while, so it is never started by opening the page). It links to the screens that do the work.
 */
import { useEffect, useState } from "react";
import type { ReactNode } from "react";
import { t } from "../../i18n";
import { toUiError, useGamesApi } from "../../api/gamesApi";
import type { LibraryFolders, LibraryList } from "../../api/types";
import { InlineLoader, Term } from "../../components/kit";
import { AreaRow } from "./CareAreas";
import type { AreaVerdict } from "./careModel";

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
  let line: ReactNode;
  let verdict: AreaVerdict | null = null;
  if (compare) {
    const updates = compare.counts.update_ready ?? 0;
    const extras = compare.counts.extras_ready ?? 0;
    if (updates + extras === 0) {
      line = t("care.games.complete");
      verdict = { tone: "good", word: t("care.state.current") };
    } else {
      // "extra content" is a glossary word: its definition is one hover or focus away.
      const [before, after] = t("care.games.ready", { updates, extras, count: extras, term: "\u0000" }).split("\u0000");
      line = (
        <>
          {before}
          <Term glossary="glossary.extra">{t("care.games.extraTerm", { count: extras })}</Term>
          {after}
        </>
      );
      verdict = { tone: "warn", word: t("care.state.behind") };
    }
  } else if (folders === null) line = t("care.games.checking");
  else if (enabled.length === 0) line = t("care.games.noFolders");
  else if (folders.packages === 0) line = t("care.games.notScanned");
  else line = t("care.games.library", { count: folders.packages, folders: enabled.length });
  return (
    <AreaRow
      name={t("care.group.games")}
      summary={failed ? t("care.games.failed") : line}
      verdict={verdict}
      action={
        <>
          {comparing ? <InlineLoader label={t("care.games.comparing")} size="sm" /> : null}
          {enabled.length > 0 && !compare && !comparing ? (
            <button type="button" className="btn-secondary care-act" onClick={run}>
              {t("care.games.compare")}
            </button>
          ) : null}
          <button type="button" className="btn-secondary care-act" onClick={enabled.length === 0 ? openLibrary : openGames}>
            {enabled.length === 0 ? t("care.games.addFolder") : t("care.games.see")}
          </button>
        </>
      }
    />
  );
}
