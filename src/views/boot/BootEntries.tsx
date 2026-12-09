// ./src/views/boot/BootEntries.tsx
/**
 * The entries of the boot menu, one row each: the card's own picture (or a plain glyph), the name, one plain line (the first thing
 * that is wrong, else the note above it, else what it starts), what kind it is, whether it starts by itself, and the row's actions: move up, move down
 * (plain buttons, so the keyboard reorders too) and Change. Change opens a panel with every other choice: start this one by itself, rename, the note,
 * the picture, remove. Change and add ask for a plan and write nothing until it is confirmed; the two arrows and the bin button move or remove the entry at once (the
 * same plan and the same safe write, with no review panel unless the plan warns, and a "Put it back" on the line that says what happened). A look-only card has no buttons.
 */
import { useEffect, useState } from "react";
import { ChevronDown, ChevronUp, Power, Trash2 } from "lucide-react";
import { t } from "../../i18n";
import { useGamesApi } from "../../api/gamesApi";
import type { BootChange, BootEntry } from "../../api/bootTypes";
import { Button, Drawer, ItemRow, StatusPill, ThreePart } from "../../components/kit";
import { ItemList } from "../care/CareRows";
import { KIND_KEY, KIND_TONE, pictureName, rowPill } from "./bootModel";

/** Pictures already asked for, by card and path (a data URL, or null when the card has none). */
const known = new Map<string, string | null>();

export function BootIcon({ card, entry }: { card: string; entry: BootEntry }) {
  const api = useGamesApi();
  const key = `${card}|${entry.icon ?? ""}`;
  const [url, setUrl] = useState<string | null>(known.get(key) ?? null);
  useEffect(() => {
    setUrl(known.get(key) ?? null);
    if (!entry.icon || known.has(key)) return;
    let live = true;
    api.iconGet({ kind: "boot", card, path: entry.icon }).then(
      (found) => {
        known.set(key, found.found ? found.data_url : null);
        if (live) setUrl(found.found ? found.data_url : null);
      },
      () => known.set(key, null),
    );
    return () => {
      live = false;
    };
  }, [api, card, entry.icon, key]);
  return (
    <span className="care-icon" data-picture={url ? "true" : "false"} aria-hidden="true">
      {url ? <img src={url} alt="" draggable={false} /> : <Power size={18} strokeWidth={1.5} />}
    </span>
  );
}

export interface EntryHandlers {
  card: string;
  canChange: boolean;
  /** Asks for the plan of a change; `label` titles the panel and `confirm` is the confirm button's words. */
  onChange: (label: string, change: BootChange, confirm: string) => void;
  /** Moves one entry at once (no review panel); the screen says so on one line with its own "Put it back". */
  onMove: (entry: BootEntry, direction: "up" | "down") => void;
  /** Takes one entry out of the menu at once (no review panel unless the plan warns); the screen says so on one line with its own "Put it back". */
  onRemove: (entry: BootEntry) => void;
  /** A move is being written: the arrows wait so two moves never overlap. */
  busy?: boolean;
  onEdit: (entry: BootEntry) => void;
}

function RowActions({ entry, h }: { entry: BootEntry; h: EntryHandlers }) {
  if (!h.canChange) return null;
  return (
    <span className="boot-actions">
      <button type="button" className="btn-secondary btn-sm icon-only" disabled={!entry.can_move_up || h.busy} aria-label={t("boot.row.up", { name: entry.name })} title={t("boot.row.up", { name: entry.name })} onClick={() => h.onMove(entry, "up")}>
        <ChevronUp size={16} aria-hidden="true" />
      </button>
      <button type="button" className="btn-secondary btn-sm icon-only" disabled={!entry.can_move_down || h.busy} aria-label={t("boot.row.down", { name: entry.name })} title={t("boot.row.down", { name: entry.name })} onClick={() => h.onMove(entry, "down")}>
        <ChevronDown size={16} aria-hidden="true" />
      </button>
      <Button size="sm" aria-label={t("boot.row.change", { name: entry.name })} onClick={() => h.onEdit(entry)}>
        {t("boot.row.change.label")}
      </Button>
      <button type="button" className="btn-secondary btn-sm icon-only" disabled={!entry.can_remove || h.busy} aria-label={t("boot.row.remove", { name: entry.name })} title={entry.can_remove ? t("boot.row.remove", { name: entry.name }) : t("boot.edit.remove.last")} onClick={() => h.onRemove(entry)}>
        <Trash2 size={16} aria-hidden="true" />
      </button>
    </span>
  );
}

function BootRow({ entry, h }: { entry: BootEntry; h: EntryHandlers }) {
  const pill = rowPill(entry);
  const firstProblem = entry.problems.find((p) => p.severity === "problem") ?? entry.problems.find((p) => p.severity === "warning");
  const fuse = firstProblem?.code === "stock_fuses";
  const sub = fuse ? t("boot.row.stock") : (firstProblem?.what_happened ?? (entry.caption ?? entry.explain));
  return (
    <ItemRow
      art={<BootIcon card={h.card} entry={entry} />}
      name={entry.name}
      sub={sub}
      status={
        <span className="boot-pills">
          <StatusPill tone={KIND_TONE[entry.kind]} icon={null}>
            {t(KIND_KEY[entry.kind])}
          </StatusPill>
          {pill ? <StatusPill tone={pill.tone}>{pill.text}</StatusPill> : null}
        </span>
      }
      lean={entry.is_default ? "update" : "quiet"}
      action={<RowActions entry={entry} h={h} />}
    />
  );
}

export function BootEntries({ entries, h }: { entries: BootEntry[]; h: EntryHandlers }) {
  const folder = entries.filter((e) => e.list === "ini_folder");
  const main = entries.filter((e) => e.list === "main");
  return (
    <div className="boot-lists">
      <ItemList>
        {main.map((e) => (
          <BootRow key={e.id} entry={e} h={h} />
        ))}
      </ItemList>
      {folder.length > 0 ? (
        <section className="boot-more" aria-labelledby="boot-more-title">
          <h3 id="boot-more-title">{t("boot.more.title")}</h3>
          <p className="care-quiet">{t("boot.more.detail")}</p>
          <ItemList>
            {folder.map((e) => (
              <BootRow key={e.id} entry={e} h={h} />
            ))}
          </ItemList>
        </section>
      ) : null}
    </div>
  );
}

/** Everything else a person can do with one entry, each as its own small form with its own button. */
export function EditEntry({ entry, icons, onClose, onChange, onRemove }: { entry: BootEntry; icons: string[]; onClose: () => void; onChange: (label: string, change: BootChange, confirm: string) => void; onRemove: (entry: BootEntry) => void }) {
  const [name, setName] = useState(entry.name);
  const [note, setNote] = useState(entry.caption ?? "");
  const [picture, setPicture] = useState(entry.icon ?? "");
  const ask = (change: BootChange, confirm: string) => {
    onClose();
    onChange(t("boot.title.change", { name: entry.name }), change, confirm);
  };
  const worry = entry.problems.filter((p) => p.severity !== "note");
  return (
    <Drawer label={t("boot.title.change", { name: entry.name })} onClose={onClose}>
      <div className="boot-edit">
        <p>{entry.explain}</p>
        {worry.map((p) => (
          <ThreePart key={p.code} what={p.what_happened} safe={p.still_safe} next={p.what_to_do} tone={p.severity === "problem" ? "danger" : "warn"} />
        ))}
        <section aria-labelledby="boot-edit-default">
          <h3 id="boot-edit-default">{t("boot.edit.default")}</h3>
          <p className="care-quiet">{entry.kind === "stock" ? t("boot.edit.default.stock") : entry.is_default ? t("boot.edit.default.is") : t("boot.edit.default.detail")}</p>
          <Button variant="primary" disabled={!entry.can_be_default || entry.is_default} onClick={() => ask({ action: "set_default", entry: entry.id }, t("boot.confirm.default", { name: entry.name }))}>
            {t("boot.edit.default.button")}
          </Button>
        </section>
        <form
          className="boot-form"
          onSubmit={(event) => {
            event.preventDefault();
            ask({ action: "rename", entry: entry.id, name }, t("boot.confirm.rename", { name }));
          }}
        >
          <label>
            {t("boot.edit.name")}
            <input value={name} maxLength={40} onChange={(e) => setName(e.target.value)} autoComplete="off" spellCheck={false} />
          </label>
          <Button type="submit" disabled={name.trim() === "" || name.trim() === entry.name}>
            {t("boot.edit.name.button")}
          </Button>
        </form>
        <form
          className="boot-form"
          onSubmit={(event) => {
            event.preventDefault();
            ask({ action: "caption", entry: entry.id, caption: note.trim() || null }, note.trim() ? t("boot.confirm.caption") : t("boot.confirm.caption.remove"));
          }}
        >
          <label>
            {t("boot.edit.note")}
            <input value={note} maxLength={100} onChange={(e) => setNote(e.target.value)} autoComplete="off" spellCheck={false} />
          </label>
          <Button type="submit" disabled={note.trim() === (entry.caption ?? "")}>
            {t("boot.edit.note.button")}
          </Button>
        </form>
        <form
          className="boot-form"
          onSubmit={(event) => {
            event.preventDefault();
            ask({ action: "icon", entry: entry.id, icon: picture || null }, picture ? t("boot.confirm.icon", { name: entry.name }) : t("boot.confirm.icon.remove", { name: entry.name }));
          }}
        >
          <label>
            {t("boot.edit.picture")}
            <select value={picture} onChange={(e) => setPicture(e.target.value)} disabled={icons.length === 0}>
              <option value="">{t("boot.edit.picture.none")}</option>
              {icons.map((path) => (
                <option key={path} value={path}>
                  {pictureName(path)}
                </option>
              ))}
            </select>
          </label>
          <Button type="submit" disabled={picture === (entry.icon ?? "")}>
            {t("boot.edit.picture.button")}
          </Button>
        </form>
        <section aria-labelledby="boot-edit-remove">
          <h3 id="boot-edit-remove">{t("boot.edit.remove")}</h3>
          <p className="care-quiet">{entry.can_remove ? t("boot.edit.remove.detail") : t("boot.edit.remove.last")}</p>
          <Button variant="danger" disabled={!entry.can_remove} onClick={() => {
              onClose();
              onRemove(entry);
            }}>
            {t("boot.edit.remove.button")}
          </Button>
        </section>
      </div>
    </Drawer>
  );
}
