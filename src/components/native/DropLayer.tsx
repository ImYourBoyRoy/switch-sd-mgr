// ./src/components/native/DropLayer.tsx
/**
 * Dropping on the window. While something that can be used is dragged over it, a calm full-window overlay says what a drop does ("Drop games or a folder to add them"); the overlay
 * never appears for a drag the app has no use for (a picture, an archive). A drop never changes anything by itself: it opens one window that says which folder(s) would be added to
 * the list of game folders (say before), and only the person's "Add" does it, through the same engine call the Games screen's own "Add a folder" uses; the window then says what was
 * added and offers "Look for games" (show after). Dropped game files offer the folder they sit in: the games themselves are found by looking through it, as always, and nothing is copied or moved.
 */
import { useEffect, useRef, useState } from "react";
import { FolderPlus } from "lucide-react";
import { t } from "../../i18n";
import { useGamesApi } from "../../api/gamesApi";
import type { LibraryFolderEdit, LibraryFolders } from "../../api/types";
import { ErrorParts, Modal, useToast } from "../kit";
import { anyWindowOpen } from "../../lib/pageFocus";
import { canHandleDrop, classifyDrop, foldersToOffer, withFolders } from "../../lib/nativeDrop";
import type { DropSource } from "../../lib/nativeDrop";

type Step = { name: "offer"; paths: string[]; fromFiles: boolean } | { name: "adding"; paths: string[]; fromFiles: boolean } | { name: "done"; added: string[]; already: string[] } | { name: "failed" };

const editsOf = (folders: LibraryFolders): LibraryFolderEdit[] => folders.folders.map((f) => ({ label: f.label, path: f.path, purpose: f.purpose, enabled: f.enabled, priority: f.priority }));
const norm = (path: string) => path.replace(/\\/g, "/").replace(/\/+$/, "").toLowerCase();

export function DropLayer({ source, onShowGames }: { source: DropSource; onShowGames?: () => void }) {
  const api = useGamesApi();
  const toast = useToast();
  const [over, setOver] = useState(false);
  const [step, setStep] = useState<Step | null>(null);
  const busy = useRef(false);

  useEffect(() => {
    let stop: (() => void) | null = null;
    let gone = false;
    source((event) => {
      if (event.type === "leave") return setOver(false);
      if (event.type === "over") return;
      // A window already open (a question, a drawer, the setup) owns the screen: a drop is not offered on top of it.
      if (anyWindowOpen() || busy.current) return setOver(false);
      const kinds = classifyDrop(event.paths);
      if (event.type === "enter") return setOver(canHandleDrop(kinds));
      setOver(false);
      const paths = foldersToOffer(kinds);
      if (paths.length > 0) setStep({ name: "offer", paths, fromFiles: kinds.games.length > 0 });
    }).then(
      (off) => {
        if (gone) off();
        else stop = off;
      },
      () => undefined,
    );
    return () => {
      gone = true;
      stop?.();
    };
  }, [source]);

  const add = async (paths: string[], fromFiles: boolean) => {
    busy.current = true;
    setStep({ name: "adding", paths, fromFiles });
    try {
      const current = await api.libraryFolders();
      const next = withFolders(editsOf(current), paths);
      if (next.added.length === 0) {
        setStep(null);
        toast.push({ tone: "neutral", text: t("native.drop.already", { count: paths.length }), ttl: 4000 });
        return;
      }
      const saved = await api.saveLibraryFolders(next.folders);
      // A path that is not a folder (a file with no ending) is not kept: the engine says it cannot be reached, so it is taken out again and the window says so.
      const broken = saved.folders.filter((f) => next.added.some((p) => norm(p) === norm(f.path)) && f.reachable === false);
      if (broken.length > 0) {
        await api.saveLibraryFolders(saved.folders.filter((f) => !broken.includes(f)).map((f) => ({ label: f.label, path: f.path, purpose: f.purpose, enabled: f.enabled, priority: f.priority })));
        setStep({ name: "failed" });
        return;
      }
      setStep({ name: "done", added: next.added, already: next.already });
    } catch {
      setStep({ name: "failed" });
    } finally {
      busy.current = false;
    }
  };

  const close = () => setStep(null);
  return (
    <>
      {over ? (
        <div className="drop-overlay" aria-hidden="true" data-testid="drop-overlay">
          <div className="drop-card">
            <FolderPlus size={40} strokeWidth={1.5} aria-hidden="true" />
            <p className="drop-title">{t("native.drop.title")}</p>
            <p className="drop-sub">{t("native.drop.sub")}</p>
          </div>
        </div>
      ) : null}
      {step && (step.name === "offer" || step.name === "adding") ? (
        <Modal label={t("native.drop.offer.title", { count: step.paths.length })} onClose={step.name === "adding" ? () => undefined : close} className="drop-dialog">
          <h2>{t("native.drop.offer.title", { count: step.paths.length })}</h2>
          <p>{t("native.drop.offer.body", { count: step.paths.length })}</p>
          <ul className="drop-paths">
            {step.paths.map((path) => (
              <li key={path} title={path}>
                {path}
              </li>
            ))}
          </ul>
          {step.fromFiles ? <p className="drop-note">{t("native.drop.offer.files")}</p> : null}
          <div className="kit-dialog-actions">
            <button type="button" className="btn-primary" disabled={step.name === "adding"} onClick={() => void add(step.paths, step.fromFiles)}>
              {t("native.drop.add", { count: step.paths.length })}
            </button>
            <button type="button" className="btn-secondary" disabled={step.name === "adding"} onClick={close}>
              {t("native.drop.notNow")}
            </button>
          </div>
        </Modal>
      ) : null}
      {step?.name === "done" ? (
        <Modal label={t("native.drop.added.title", { count: step.added.length })} onClose={close} className="drop-dialog">
          <h2>{t("native.drop.added.title", { count: step.added.length })}</h2>
          <p>{t("native.drop.added.body")}</p>
          <ul className="drop-paths">
            {step.added.map((path) => (
              <li key={path} title={path}>
                {path}
              </li>
            ))}
          </ul>
          <div className="kit-dialog-actions">
            {onShowGames ? (
              <button
                type="button"
                className="btn-primary"
                onClick={() => {
                  close();
                  onShowGames();
                }}
              >
                {t("native.drop.look")}
              </button>
            ) : null}
            <button type="button" className={onShowGames ? "btn-secondary" : "btn-primary"} onClick={close}>
              {t("native.drop.done")}
            </button>
          </div>
        </Modal>
      ) : null}
      {step?.name === "failed" ? (
        <Modal label={t("native.drop.err.what")} onClose={close} className="drop-dialog">
          <ErrorParts what={t("native.drop.err.what")} safe={t("native.drop.err.safe")} next={t("native.drop.err.next")} calm={false} />
          <div className="kit-dialog-actions">
            <button type="button" className="btn-primary" onClick={close}>
              {t("native.drop.done")}
            </button>
          </div>
        </Modal>
      ) : null}
    </>
  );
}
