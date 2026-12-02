// ./src/views/boot/BootAdd.tsx
/**
 * "Add a way to start your console": the three things the menu can start, in plain words, each with its own button. A way that cannot be added on this card
 * (an emuMMC entry on a card with no emuMMC, anything without Atmosphere) says why, in the engine's words, instead of a button that does nothing. The original
 * firmware carries its fuse warning before anything is added and is never offered as the entry that starts by itself.
 */
import { useState } from "react";
import { Plus, TriangleAlert } from "lucide-react";
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import type { BootChange, BootStatus, BootTemplate } from "../../api/bootTypes";
import { Button, Drawer } from "../../components/kit";
import { pictureName } from "./bootModel";

type Ask = (label: string, change: BootChange, confirm: string) => void;

/** The first free name for a template ("CFW - SysNAND", then "CFW - SysNAND 2"). */
export function freeName(base: string, taken: string[]): string {
  if (!taken.includes(base)) return base;
  for (let n = 2; n < 100; n += 1) if (!taken.includes(`${base} ${n}`)) return `${base} ${n}`;
  return base;
}

function AddForm({ template, status, onClose, onAsk }: { template: BootTemplate; status: BootStatus; onClose: () => void; onAsk: Ask }) {
  const taken = status.entries.map((e) => e.name);
  const [name, setName] = useState(freeName(template.name, taken));
  const [note, setNote] = useState("");
  const [picture, setPicture] = useState("");
  const [start, setStart] = useState(false);
  const clash = taken.includes(name.trim());
  return (
    <Drawer label={t("boot.add.drawer", { name: t(`boot.template.${template.id}.name` as StringKey) })} onClose={onClose}>
      <form
        className="boot-edit"
        onSubmit={(event) => {
          event.preventDefault();
          onClose();
          onAsk(t("boot.title.add"), { action: "add", template: template.id, name: name.trim(), caption: note.trim() || undefined, icon: picture || undefined, make_default: start && template.can_be_default }, t("boot.confirm.add", { name: name.trim() }));
        }}
      >
        <p>{t(`boot.template.${template.id}.words` as StringKey)}</p>
        {template.warning ? (
          <p className="boot-warn" role="note">
            <TriangleAlert size={18} aria-hidden="true" /> {template.warning}
          </p>
        ) : null}
        <label>
          {t("boot.edit.name")}
          <input value={name} maxLength={40} onChange={(e) => setName(e.target.value)} autoComplete="off" spellCheck={false} aria-invalid={clash ? "true" : undefined} />
        </label>
        {clash ? <p className="care-quiet">{t("boot.add.taken")}</p> : null}
        <label>
          {t("boot.edit.note")}
          <input value={note} maxLength={100} onChange={(e) => setNote(e.target.value)} autoComplete="off" spellCheck={false} />
        </label>
        <label>
          {t("boot.edit.picture")}
          <select value={picture} onChange={(e) => setPicture(e.target.value)} disabled={status.icons.length === 0}>
            <option value="">{t("boot.edit.picture.none")}</option>
            {status.icons.map((path) => (
              <option key={path} value={path}>
                {pictureName(path)}
              </option>
            ))}
          </select>
        </label>
        {template.can_be_default ? (
          <label className="boot-check">
            <input type="checkbox" checked={start} onChange={(e) => setStart(e.target.checked)} />
            {t("boot.add.start")}
          </label>
        ) : (
          <p className="care-quiet">{t("boot.add.neverDefault")}</p>
        )}
        <Button type="submit" variant="primary" size="lg" disabled={name.trim() === "" || clash}>
          {t("boot.add.review")}
        </Button>
      </form>
    </Drawer>
  );
}

export function BootAdd({ status, canChange, onAsk }: { status: BootStatus; canChange: boolean; onAsk: Ask }) {
  const [adding, setAdding] = useState<BootTemplate | null>(null);
  return (
    <section className="boot-add" id="boot-add" aria-labelledby="boot-add-title" tabIndex={-1}>
      <div className="hb-head">
        <h2 id="boot-add-title">{t("boot.add.title")}</h2>
      </div>
      <p className="care-quiet">{t("boot.add.lead")}</p>
      <ul className="boot-templates">
        {status.templates.map((tpl) => (
          <li key={tpl.id} className="boot-template" data-kind={tpl.kind}>
            <h3>{t(`boot.template.${tpl.id}.name` as StringKey)}</h3>
            <p>{t(`boot.template.${tpl.id}.words` as StringKey)}</p>
            {tpl.warning ? (
              <p className="boot-warn">
                <TriangleAlert size={16} aria-hidden="true" /> {t("boot.template.stock.warn")}
              </p>
            ) : null}
            {!tpl.available && tpl.why_not ? (
              <p className="boot-why" id={`boot-why-${tpl.id}`}>
                {tpl.why_not.what_happened} {tpl.why_not.what_to_do}
              </p>
            ) : null}
            {canChange ? (
              <Button icon={<Plus size={16} aria-hidden="true" />} disabled={!tpl.available} aria-describedby={!tpl.available ? `boot-why-${tpl.id}` : undefined} onClick={() => setAdding(tpl)}>
                {t("boot.add.button", { name: t(`boot.template.${tpl.id}.name` as StringKey) })}
              </Button>
            ) : null}
          </li>
        ))}
      </ul>
      {adding ? <AddForm template={adding} status={status} onClose={() => setAdding(null)} onAsk={onAsk} /> : null}
    </section>
  );
}
