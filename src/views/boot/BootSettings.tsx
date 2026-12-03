// ./src/views/boot/BootSettings.tsx
/** What starts by itself and how long the menu waits: one compact row of two small selects. Each choice goes through the same plan as every other change. */
import { t } from "../../i18n";
import type { BootChange, BootStatus } from "../../api/bootTypes";
import { WAIT_CHOICES, seconds } from "./bootModel";

const NONE = "";

export function BootSettings({ status, canChange, onAsk }: { status: BootStatus; canChange: boolean; onAsk: (label: string, change: BootChange, confirm: string) => void }) {
  const choosable = status.entries.filter((entry) => entry.can_be_default);
  const current = status.default?.entry ?? NONE;
  // The default entry may be one the menu cannot offer again (for example a stock entry): it is still shown, so the select never lies.
  const options = status.default && !choosable.some((entry) => entry.id === status.default?.entry) ? [{ id: status.default.entry, name: status.default.name }, ...choosable] : choosable;
  const chooseDefault = (id: string) => {
    if (id === NONE) onAsk(t("boot.title.default"), { action: "clear_default" }, t("boot.confirm.noDefault"));
    else {
      const entry = status.entries.find((e) => e.id === id);
      if (entry) onAsk(t("boot.title.default"), { action: "set_default", entry: id }, t("boot.confirm.default", { name: entry.name }));
    }
  };
  return (
    <section className="boot-timing" aria-label={t("boot.settings.title")} id="boot-settings">
      <label htmlFor="boot-default-select">{t("boot.settings.default")}</label>
      <select id="boot-default-select" value={current} disabled={!canChange} onChange={(e) => chooseDefault(e.target.value)}>
        <option value={NONE}>{t("boot.settings.default.none")}</option>
        {options.map((entry) => (
          <option key={entry.id} value={entry.id}>
            {entry.name}
          </option>
        ))}
      </select>
      <label htmlFor="boot-wait-select">{t("boot.settings.wait")}</label>
      <select id="boot-wait-select" value={status.wait_seconds} disabled={!canChange} onChange={(e) => onAsk(t("boot.title.wait"), { action: "wait", seconds: Number(e.target.value) }, t("boot.confirm.wait", { count: Number(e.target.value) }))}>
        {WAIT_CHOICES.map((n) => (
          <option key={n} value={n}>
            {seconds(n)}
          </option>
        ))}
      </select>
    </section>
  );
}
