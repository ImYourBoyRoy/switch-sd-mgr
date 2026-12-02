// ./src/views/boot/BootSettings.tsx
/** What starts by itself and how long the menu waits: two plain settings of the whole menu, each changed through the same plan. */
import { useState } from "react";
import { Timer } from "lucide-react";
import { t } from "../../i18n";
import type { BootChange, BootStatus } from "../../api/bootTypes";
import { Button, SettingRow, SettingsCard } from "../../components/kit";
import { WAIT_CHOICES, seconds } from "./bootModel";

export function BootSettings({ status, canChange, onAsk }: { status: BootStatus; canChange: boolean; onAsk: (label: string, change: BootChange, confirm: string) => void }) {
  const [wait, setWait] = useState(status.wait_seconds);
  return (
    <SettingsCard icon={Timer} title={t("boot.settings.title")} help={t("boot.settings.help")} id="boot-settings">
      <SettingRow label={t("boot.settings.default")} hint={status.default ? t("boot.settings.default.is", { name: status.default.name }) : t("boot.settings.default.none")}>
        {canChange && status.default ? (
          <Button onClick={() => onAsk(t("boot.title.default"), { action: "clear_default" }, t("boot.confirm.noDefault"))}>{t("boot.settings.default.clear")}</Button>
        ) : null}
      </SettingRow>
      <SettingRow label={t("boot.settings.wait")} hint={t("boot.settings.wait.hint", { time: seconds(status.wait_seconds) })}>
        {canChange ? (
          <form
            className="boot-wait"
            onSubmit={(event) => {
              event.preventDefault();
              onAsk(t("boot.title.wait"), { action: "wait", seconds: wait }, t("boot.confirm.wait", { count: wait }));
            }}
          >
            <label className="sr-only" htmlFor="boot-wait-select">
              {t("boot.settings.wait")}
            </label>
            <select id="boot-wait-select" value={wait} onChange={(e) => setWait(Number(e.target.value))}>
              {WAIT_CHOICES.map((n) => (
                <option key={n} value={n}>
                  {seconds(n)}
                </option>
              ))}
            </select>
            <Button type="submit" disabled={wait === status.wait_seconds}>
              {t("boot.settings.wait.button")}
            </Button>
          </form>
        ) : null}
      </SettingRow>
    </SettingsCard>
  );
}
