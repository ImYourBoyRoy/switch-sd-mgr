// ./src/views/boot/BootMenuView.tsx
/**
 * Boot menu: how the console starts from this card, in plain words. Hekate's start-up menu is read from the card (every entry of its menu file and of its
 * `ini` folder), each entry is named for what it starts (emuMMC with Atmosphere, the console's own storage with Atmosphere, the original firmware, a
 * program), and one change at a time can be made: add one of the three ways, rename, move, choose what starts by itself, change the waiting time,
 * choose a picture, remove. Every change goes through the same plan (say before), work, result (show after) and Undo as everything else that writes a
 * card; a card this app may not change (the main card) is look only and has no buttons. A card with no Hekate gets a calm explanation, not an error.
 */
import { useState } from "react";
import { Button, ErrorPanel, Fold, SkeletonRows, SummaryPanel, ThreePart } from "../../components/kit";
import { t } from "../../i18n";
import type { BootEntry } from "../../api/bootTypes";
import { LookOnlyBanner } from "../care/CareTiles";
import { CareHeader } from "../care/CareHeader";
import { BootAdd } from "./BootAdd";
import { BootChange } from "./BootChange";
import { BootEntries, EditEntry } from "./BootEntries";
import { MoveLine } from "./MoveLine";
import { BootRunsBar } from "./BootRunsBar";
import { BootSettings } from "./BootSettings";
import { heroOf, needsLook } from "./bootModel";
import { useBootChange, useBootScreen } from "./useBootMenu";

export function BootMenuView({ openHomebrew }: { openHomebrew: () => void }) {
  const { cardRef, cardName, status, loading, error, reload, canChange, lookOnly, why, runsVersion } = useBootScreen();
  const change = useBootChange(cardRef, reload);
  const [editing, setEditing] = useState<BootEntry | null>(null);
  const hero = status ? heroOf(status, canChange) : null;
  const looks = status ? needsLook(status) : [];
  const ask = (label: string, c: Parameters<typeof change.start>[1], confirm: string) => change.start(label, c, confirm);
  const jumpToAdd = () => {
    const box = document.getElementById("boot-add");
    box?.scrollIntoView?.({ block: "start" });
    box?.focus();
  };
  let action: React.ReactNode = null;
  if (hero?.action === "add") {
    action = (
      <Button variant="primary" size="lg" onClick={jumpToAdd}>
        {t("boot.hero.add")}
      </Button>
    );
  } else if (hero?.action === "homebrew") {
    action = (
      <Button variant="primary" size="lg" onClick={openHomebrew}>
        {t("boot.hero.openHomebrew")}
      </Button>
    );
  }
  const showMenu = status !== null && status.state !== "no_hekate";
  return (
    <div className="view care-view boot-view">
      <CareHeader title={t("boot.title")} subtitle={status ? t("boot.subtitle.card", { name: cardName }) : t("boot.subtitle")} lookAgain={reload} working={loading} loading={loading && !status} disabled={!cardRef} primary={Boolean(action)} />
      {error ? <ErrorPanel error={error} onRetry={reload} /> : null}
      {status && lookOnly ? <LookOnlyBanner text={why} /> : null}
      {canChange && change.state.phase === "idle" && change.quick.phase === "idle" ? <BootRunsBar cardRef={cardRef} version={runsVersion} onUndo={(run) => change.undo(run, t("care.undo.title"))} /> : null}
      {loading && !status ? <SkeletonRows kind="care" count={3} /> : null}
      {status && hero ? (
        <div className="care-body" data-busy={loading ? "true" : undefined}>
          <SummaryPanel id="boot-hero-title" mood={hero.mood} title={hero.title} action={action}>
            <p>{hero.detail}</p>
          </SummaryPanel>
          {showMenu && status.entries.length > 0 ? (
            <section className="hb-section" aria-labelledby="boot-entries-title">
              <div className="hb-head">
                <h2 id="boot-entries-title">{t("boot.entries.title")}</h2>
                <span className="hb-count num">{status.entries.length}</span>
                <MoveLine quick={change.quick} onPutBack={change.putBack} onDismiss={change.dismissQuick} />
              </div>
              <BootEntries entries={status.entries} h={{ card: cardRef ?? "", canChange, onChange: ask, onMove: (e, d) => change.move(e, d), onRemove: (e) => change.remove(e), busy: change.quick.phase === "moving" || change.quick.phase === "putting-back", onEdit: setEditing }} />
            </section>
          ) : null}
          {looks.length > 0 ? (
            <section className="hb-section" aria-labelledby="boot-look-title">
              <div className="hb-head">
                <h2 id="boot-look-title">{t("boot.look.title")}</h2>
                <span className="hb-count num">{looks.length}</span>
              </div>
              {looks.map((n) => (
                <ThreePart key={`${n.code}-${n.entry ?? ""}`} what={n.what_happened} safe={n.still_safe} next={n.what_to_do} tone={n.severity === "problem" ? "danger" : "warn"} wide />
              ))}
            </section>
          ) : null}
          {showMenu && status.entries.length > 0 ? <BootSettings key={`${status.wait_seconds}-${status.default?.entry ?? ""}`} status={status} canChange={canChange} onAsk={ask} /> : null}
          {showMenu ? <BootAdd status={status} canChange={canChange} onAsk={ask} /> : null}
          {showMenu ? (
            <>
              <div className="fold-group">
                <Fold title={t("boot.fold.safe")}>
                  <p>{t("boot.fold.safe.1")}</p>
                  <p>{t("boot.fold.safe.2")}</p>
                </Fold>
                <Fold title={t("boot.fold.files")}>
                  <ul className="boot-files">
                    {status.files.map((f) => (
                      <li key={f.path}>{t("boot.fold.files.line", { path: f.path, count: f.entries, endings: t(`boot.endings.${f.line_endings}` as Parameters<typeof t>[0]) })}</li>
                    ))}
                  </ul>
                  <p>{t("boot.fold.files.note")}</p>
                </Fold>
              </div>
            </>
          ) : null}
        </div>
      ) : null}
      {editing ? <EditEntry entry={editing} icons={status?.icons ?? []} onClose={() => setEditing(null)} onChange={ask} onRemove={(e) => change.remove(e)} /> : null}
      <BootChange flow={change} cardName={cardName} danger={(action) => action === "remove"} />
    </div>
  );
}
