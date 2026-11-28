// ./src/views/games/CloneParts.tsx
/**
 * The pieces of the "Clone to a new SD" screen: a category tile (a tick, the size, a plain explanation, what is inside with a tick for each
 * folder or game), a layout choice (A, B or C with what it carries and whether it fits), the one-click "Leave out X" buttons and the
 * "coming next" summary. They only show the plan and report what the person ticked; nothing here writes anything.
 */
import { useId } from "react";
import { AlertTriangle, CheckCircle2, Lock } from "lucide-react";
import { t } from "../../i18n";
import { formatBytes } from "../../api/format";
import type { CloneCategory, CloneDeselect, CloneItem, CloneLayout, ClonePlan } from "../../api/types";
import { Badge, Disclosure, Modal } from "../../components/kit";
import { activeLayout, isFolderSkipped, overBy } from "./cloneState";
import type { CloneChoices, TileState } from "./cloneState";

const gameIdOf = (item: CloneItem): string => item.applicationId ?? item.id.replace(/^game:/, "");

function countText(cat: CloneCategory): string | null {
  if (cat.id === "emummc" || cat.count === null) return null;
  return t(cat.id === "games_on_card" ? "clone.tile.count.games" : "clone.tile.count.files", { count: cat.count });
}

/** The line about what is inside the emuMMC, from the details the engine could read (it needs the console keys for the games). */
function emummcFacts(cat: CloneCategory): string | null {
  if (cat.id !== "emummc") return null;
  const d = cat.details as { system_software?: string | null; games_on_console_storage?: number | null; games_bytes?: number | null; saves?: { bytes?: number } | null };
  const version = d.system_software ?? "?";
  if (d.games_on_console_storage == null) return d.system_software ? t("clone.emummc.factsShort", { version }) : null;
  return t("clone.emummc.facts", { games: d.games_on_console_storage, gamesSize: formatBytes(d.games_bytes ?? 0), saves: formatBytes(d.saves?.bytes ?? 0), version });
}

function ItemRow({ item, choices, enabled, onFolder, onGame }: { item: CloneItem; choices: CloneChoices; enabled: boolean; onFolder: (path: string) => void; onGame: (id: string) => void }) {
  const folderSkipped = item.kind === "folder" && item.path !== null && isFolderSkipped(item.path, choices.skipFolders);
  const skipped = item.kind === "game" ? choices.skipGames.includes(gameIdOf(item)) : folderSkipped;
  const name = item.kind === "files" ? t("clone.item.loose") : item.label;
  return (
    <li className="clone-item" data-skipped={skipped ? "true" : "false"}>
      <div className="clone-item-row">
        {item.selectable ? (
          <label className="clone-item-check">
            <input type="checkbox" checked={!skipped} disabled={!enabled} aria-label={t("clone.item.copy", { name })} onChange={() => (item.kind === "game" ? onGame(gameIdOf(item)) : item.path !== null && onFolder(item.path))} />
            <span>{name}</span>
          </label>
        ) : (
          <span className="clone-item-check">
            {item.kind === "emummc_game" ? <Lock size={14} aria-hidden="true" /> : null}
            <span>{name}</span>
          </span>
        )}
        <span className="clone-item-size">{formatBytes(item.bytes)}</span>
      </div>
      {item.kind === "emummc_game" ? <p className="drawer-note">{t("clone.item.inEmummc")}</p> : null}
      {item.hasUpdate ? <p className="drawer-note">{t("clone.item.hasUpdate")}</p> : null}
      {item.children.length > 0 ? (
        <ul className="clone-children">
          {item.children.map((child) => {
            const childSkipped = isFolderSkipped(child.path, choices.skipFolders);
            const parentSkipped = item.path !== null && isFolderSkipped(item.path, choices.skipFolders);
            return (
              <li className="clone-item-row" key={child.path} data-skipped={childSkipped ? "true" : "false"}>
                <label className="clone-item-check">
                  <input type="checkbox" checked={!childSkipped} disabled={!enabled || parentSkipped} aria-label={t("clone.item.copy", { name: child.path })} onChange={() => onFolder(child.path)} />
                  <span>{child.path}</span>
                </label>
                <span className="clone-item-size">{formatBytes(child.bytes)}</span>
              </li>
            );
          })}
        </ul>
      ) : null}
    </li>
  );
}

export function CategoryTile({ cat, state, choices, onToggle, onFolder, onGame }: { cat: CloneCategory; state: TileState; choices: CloneChoices; onToggle: () => void; onFolder: (path: string) => void; onGame: (id: string) => void }) {
  const noteId = useId();
  const checked = state.kind === "required" || (state.kind === "free" && state.checked);
  const itemsOn = checked;
  const facts = emummcFacts(cat);
  const count = countText(cat);
  const note = state.kind === "required" ? t("clone.tile.required") : state.kind === "locked" ? state.reason : state.kind === "free" && !cat.selectedByDefault && !checked ? t("clone.tile.offByDefault") : null;
  return (
    <li className="clone-tile" data-state={state.kind === "free" ? (checked ? "on" : "off") : state.kind}>
      <div className="clone-tile-head">
        <label className="clone-tile-check">
          <input type="checkbox" checked={checked} disabled={state.kind !== "free"} aria-label={t("clone.tile.copy", { name: cat.label })} aria-describedby={note ? noteId : undefined} onChange={onToggle} />
          <span className="clone-tile-name">{cat.label}</span>
        </label>
        <span className="clone-tile-size">{cat.sizeKnown ? formatBytes(cat.bytes) : t("clone.tile.sizeUnknown")}</span>
      </div>
      <p className="clone-tile-explain">{cat.explanation}</p>
      {count || (checked && cat.skippedBytes > 0) ? (
        <p className="drawer-note">
          {[count, checked && cat.skippedBytes > 0 ? t("clone.tile.leavingOut", { size: formatBytes(cat.skippedBytes) }) : null].filter(Boolean).join(" · ")}
        </p>
      ) : null}
      {facts ? <p className="drawer-note">{facts}</p> : null}
      {cat.id === "emummc" && cat.items.length > 0 ? <p className="drawer-note">{t("clone.emummc.inseparable")}</p> : null}
      {note ? (
        <p className="clone-tile-note" id={noteId}>
          {state.kind !== "free" ? <Lock size={14} aria-hidden="true" /> : null}
          <span>{note}</span>
        </p>
      ) : null}
      {cat.items.length > 0 ? (
        <Disclosure label={t("clone.tile.inside")}>
          <ul className="clone-items" aria-label={t("clone.items.list", { name: cat.label })}>
            {cat.items.map((item) => (
              <ItemRow key={item.id} item={item} choices={choices} enabled={itemsOn} onFolder={onFolder} onGame={onGame} />
            ))}
          </ul>
          {cat.moreCount > 0 ? <p className="drawer-note">{t("clone.item.more", { count: cat.moreCount, size: formatBytes(cat.moreBytes) })}</p> : null}
        </Disclosure>
      ) : null}
    </li>
  );
}

function FitLine({ layout }: { layout: CloneLayout }) {
  const { fit } = layout;
  if (fit.fits === null || fit.freeBytes === null) return <p className="clone-fit" data-fit="unknown">{t("clone.layout.unknown")}</p>;
  if (fit.fits) {
    return (
      <p className="clone-fit" data-fit="yes">
        <CheckCircle2 size={16} aria-hidden="true" /> {t("clone.layout.fits", { size: formatBytes(Math.max(0, fit.freeBytes - fit.neededBytes)) })}
      </p>
    );
  }
  return (
    <p className="clone-fit" data-fit="no">
      <AlertTriangle size={16} aria-hidden="true" /> {t("clone.layout.over", { size: formatBytes(overBy(layout)) })}
    </p>
  );
}

export function LayoutChoice({ layout, selected, hasEmummc, onPick }: { layout: CloneLayout; selected: boolean; hasEmummc: boolean; onPick: () => void }) {
  const noteId = useId();
  const inputId = useId();
  return (
    <div className="clone-layout" data-selected={selected ? "true" : "false"} data-unavailable={layout.available ? "false" : "true"}>
      <div className="clone-layout-pick">
        <input id={inputId} type="radio" name="clone-layout" value={layout.id} checked={selected} disabled={!layout.available} onChange={onPick} aria-describedby={noteId} />
        <span className="clone-layout-text">
          <span className="clone-layout-title">
            <label htmlFor={inputId} className="clone-layout-name">
              {layout.label}
            </label>
            {layout.recommended ? <Badge tone="accent">{t("clone.layout.recommended")}</Badge> : null}
            {!layout.available ? <Badge tone="neutral">{t("clone.layout.unavailable")}</Badge> : null}
          </span>
          <span className="clone-layout-summary" id={noteId}>
            {layout.available ? layout.plainSummary : (layout.unavailableReason ?? layout.plainSummary)}
          </span>
        </span>
      </div>
      {layout.available ? <FitLine layout={layout} /> : null}
      {layout.id === "C" ? <p className="clone-cannot">{t(hasEmummc ? "clone.layout.C.cannot" : "clone.layout.C.plain")}</p> : null}
      {layout.available ? (
        <Disclosure label={t("clone.layout.more")}>
          <div className="clone-carries">
            <div>
              <h4>{t("clone.layout.carries")}</h4>
              <ul>
                {layout.carries.map((c) => (
                  <li key={c}>{c}</li>
                ))}
              </ul>
            </div>
            <div>
              <h4>{t("clone.layout.doesNot")}</h4>
              <ul>
                {layout.doesNotCarry.map((c) => (
                  <li key={c}>{c}</li>
                ))}
              </ul>
            </div>
          </div>
        </Disclosure>
      ) : null}
    </div>
  );
}

/** "Leave out X to make it fit", one button each; pressing one ticks that thing off and the plan is made again. */
export function LeaveOutButtons({ suggestions, onLeaveOut }: { suggestions: CloneDeselect[]; onLeaveOut: (d: CloneDeselect) => void }) {
  return (
    <ul className="clone-suggest" aria-label={t("clone.deselect.title")}>
      {suggestions.map((d) => (
        <li key={`${d.kind}:${d.id}`}>
          <button type="button" className="btn-secondary" onClick={() => onLeaveOut(d)}>
            {t("clone.deselect.leaveOut", { name: d.label })}
            <span className="clone-suggest-frees">{t("clone.deselect.frees", { size: formatBytes(d.freesBytes) })}</span>
          </button>
        </li>
      ))}
    </ul>
  );
}

/** The "Clone writing is coming next" summary: exactly what the plan would do. Pressing Clone opens this; nothing is written. */
export function CloneSummary({ plan, choices, sourceName, destName, onClose }: { plan: ClonePlan; choices: CloneChoices; sourceName: string; destName: string; onClose: () => void }) {
  const layout = activeLayout(plan, choices);
  const kept = plan.categories.filter((c) => c.selected && c.present);
  const carry = kept.map((c) => `${c.label} (${formatBytes(c.selectedBytes > 0 ? c.selectedBytes : c.bytes)})`).join(", ");
  const left = [...(layout?.doesNotCarry ?? [])].filter((x) => !x.startsWith("The console's own internal storage"));
  const toCard = plan.destination.kind === "card";
  return (
    <Modal label={t("clone.next.title")} onClose={onClose} className="clone-summary">
      <h2>{t("clone.next.title")}</h2>
      <p>{t("clone.next.body")}</p>
      <ol className="clone-steps" aria-label={t("clone.next.list")}>
        <li>{t("clone.next.from", { source: sourceName })}</li>
        <li>{toCard ? t("clone.next.toCard", { dest: destName, layout: layout?.label ?? "" }) : t("clone.next.toSize", { size: destName, layout: layout?.label ?? "" })}</li>
        <li>{t("clone.next.carry", { list: carry })}</li>
        {left.length > 0 ? <li>{t("clone.next.leave", { list: left.join("; ") })}</li> : null}
        {layout && layout.fit.freeBytes !== null ? <li>{t("clone.next.space", { needed: formatBytes(layout.fit.neededBytes), free: formatBytes(layout.fit.freeBytes) })}</li> : null}
        <li>{t("clone.next.check")}</li>
      </ol>
      <p className="drawer-note">
        {t("clone.reassure")} {t("clone.next.hash", { hash: plan.planHash })}
      </p>
      <div className="kit-dialog-actions">
        <button type="button" className="btn-primary" onClick={onClose}>
          {t("clone.next.close")}
        </button>
      </div>
    </Modal>
  );
}
