/**
 * The Games tile of My SD: what the game library holds and how this card compares with it. The comparison only reads the card's game list, so it
 * starts by itself once the library is known, in the background (the rest of the page never waits for it); a failed read leaves a button to try again.
 * It links to the screens that do the work.
 */
import { useEffect, useRef, useState } from "react";
import type { ReactNode } from "react";
import { Gamepad2 } from "lucide-react";
import { t } from "../../i18n";
import { toUiError, useGamesApi, useReadControls } from "../../api/gamesApi";
import type { LibraryFolders, LibraryList } from "../../api/types";
import { Button, StatTile, StatusPill, Term } from "../../components/kit";
import { rememberedLine } from "../games/gamesCheckModel";
import { useCheckMemory } from "../games/useGamesCheck";

const compareQuery = (cardId: string) => ({ query: "", filters: [], sort: "name" as const, group: "none" as const, cardId });

export function GamesTile({ cardRef, cardId, openGames, openLibrary }: { cardRef: string; cardId: string; openGames: () => void; openLibrary: () => void }) {
  const api = useGamesApi();
  const { peek } = useReadControls();
  // What the last "Check my games" found on this card (nothing is shown for a card that was never checked).
  const lastCheck = rememberedLine(useCheckMemory(cardRef).remembered);
  // What the shared store already holds (the folders, how this card compares) is drawn at once; it is read again only after a change to the library or the games.
  const [folders, setFolders] = useState<LibraryFolders | null>(() => peek(() => api.libraryFolders()) ?? null);
  const [compare, setCompare] = useState<LibraryList | null>(() => (cardId ? (peek(() => api.libraryList(compareQuery(cardId))) ?? null) : null));
  const [comparing, setComparing] = useState(false);
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    let live = true;
    setCompare(cardId ? (peek(() => api.libraryList(compareQuery(cardId))) ?? null) : null);
    api.libraryFolders().then(
      (found) => live && setFolders(found),
      () => live && setFolders(null),
    );
    return () => {
      live = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [api, cardRef]);
  const run = () => {
    setComparing(true);
    setFailed(false);
    api.libraryList(compareQuery(cardId)).then(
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
  // Once per card: reading changes nothing, so the person is not asked to press a button for it. A failed read is retried by the button, not in a loop.
  const started = useRef<string | null>(null);
  const canCompare = enabled.length > 0 && (folders?.packages ?? 0) > 0;
  const runRef = useRef(run);
  runRef.current = run;
  const compareRef = useRef(compare);
  compareRef.current = compare;
  useEffect(() => {
    if (!canCompare || cardId === "" || started.current === cardRef) return;
    started.current = cardRef;
    // Already compared (the answer came from the shared store): nothing to read.
    if (compareRef.current) return;
    runRef.current();
  }, [canCompare, cardId, cardRef]);
  let line: ReactNode;
  let status: ReactNode = null;
  let tone: "good" | "accent" | "neutral" = "neutral";
  if (compare) {
    const updates = compare.counts.update_ready ?? 0;
    const extras = compare.counts.extras_ready ?? 0;
    if (updates + extras === 0) {
      line = t("care.games.complete");
      status = <StatusPill tone="good">{t("care.state.current")}</StatusPill>;
      tone = "good";
    } else {
      // "extra content" is a glossary word: its definition is one hover or focus away.
      // Say only what is true: "0 updates and ..." is not a sentence a person can act on.
      if (extras === 0) line = t("care.games.updatesOnly", { count: updates });
      else {
        const [before, after] = (updates === 0 ? t("care.games.extrasOnly", { count: extras, term: "\u0000" }) : t("care.games.ready", { updates, extras, count: extras, term: "\u0000" })).split("\u0000");
        line = (
          <>
            {before}
            <Term glossary="glossary.extra">{t("care.games.extraTerm", { count: extras })}</Term>
            {after}
          </>
        );
      }
      status = <StatusPill tone="accent">{t("care.state.behind")}</StatusPill>;
      tone = "accent";
    }
  } else if (folders === null) line = t("care.games.checking");
  else if (enabled.length === 0) line = t("care.games.noFolders");
  else if (folders.packages === 0) line = t("care.games.notScanned");
  else line = t("care.games.library", { count: folders.packages, folders: enabled.length });
  const open = enabled.length === 0 ? openLibrary : openGames;
  return (
    <StatTile
      icon={Gamepad2}
      title={t("care.group.games")}
      tone={tone}
      status={status}
      line={
        <>
          {failed ? t("care.games.failed") : line}
          {lastCheck ? <span className="gcheck-last" data-tone={lastCheck.tone}>{lastCheck.text}</span> : null}
        </>
      }
      action={
        <>
          {enabled.length > 0 && !compare && (comparing || failed) ? (
            <Button busy={comparing} disabled={comparing} onClick={run}>
              {comparing ? t("care.games.comparing") : t("common.tryAgain")}
            </Button>
          ) : null}
          <Button variant="quiet" onClick={open}>
            {enabled.length === 0 ? t("care.games.addFolder") : t("care.games.see")}
          </Button>
        </>
      }
    />
  );
}
