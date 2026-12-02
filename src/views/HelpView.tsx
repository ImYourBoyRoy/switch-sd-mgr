// ./src/views/HelpView.tsx
/** Help: what each page is for, the short answers about safety and undo, why some extras have no name, and Activity (what the app did in this session). */
import { useState } from "react";
import { Boxes, Coffee, Compass, Cpu, Gamepad2, HeartPulse, LifeBuoy, MemoryStick, Power, Settings, ShieldCheck, Tags, Undo2 } from "lucide-react";
import type { LucideIcon } from "lucide-react";
import { t } from "../i18n";
import type { StringKey } from "../i18n";
import { PageHeader } from "../components/ui";
import { Button, FilterChips, IconTile, SettingsCard, StatusPill } from "../components/kit";
import type { IconTone, PillTone } from "../components/kit";
import type { LogEntry, LogType } from "../app-types";

interface HelpViewProps {
  /** What the app did in this session, oldest first. */
  logs: LogEntry[];
  openWalkthrough: () => void;
  openSettings: () => void;
  openExternal: (url: string) => void;
}

const PAGES: Array<[StringKey, StringKey, LucideIcon]> = [
  ["nav.mysd", "help.pages.mysd", MemoryStick],
  ["nav.homebrew", "help.pages.homebrew", Boxes],
  ["nav.boot", "help.pages.boot", Power],
  ["nav.system", "help.pages.system", Cpu],
  ["nav.games", "help.pages.games", Gamepad2],
  ["nav.section.care", "help.pages.care", HeartPulse],
];

const KIND_WORDS: Record<LogType, StringKey> = {
  info: "help.activity.info",
  success: "help.activity.success",
  warn: "help.activity.warn",
  error: "help.activity.error",
};

const KIND_TONE: Record<LogType, PillTone> = { info: "neutral", success: "good", warn: "warn", error: "danger" };
const KIND_ORDER: LogType[] = ["success", "info", "warn", "error"];

/** The entries a filter keeps, in the order they happened. Pure, so it is tested. */
export function filterActivity(logs: readonly LogEntry[], kind: LogType | "all"): LogEntry[] {
  return kind === "all" ? [...logs] : logs.filter((entry) => entry.type === kind);
}

/** What the app did in this session, in order, with one chip per kind of line. It stays on this computer and is empty when the app starts. */
function Activity({ logs }: { logs: LogEntry[] }) {
  const [kind, setKind] = useState<LogType | "all">("all");
  const shown = filterActivity(logs, kind);
  const choices = [{ id: "all" as const, label: t("help.activity.chip.all"), count: logs.length }, ...KIND_ORDER.filter((k) => logs.some((l) => l.type === k)).map((k) => ({ id: k, label: t(KIND_WORDS[k]), count: logs.filter((l) => l.type === k).length }))];
  return (
    <section className="settings-card" aria-labelledby="help-activity">
      <div className="panel-header">
        <div>
          <h2 id="help-activity">{t("help.activity.title")}</h2>
          <small>{t("help.activity.lead")}</small>
        </div>
      </div>
      {logs.length === 0 ? (
        <p className="muted-color">{t("help.activity.empty")}</p>
      ) : (
        <>
          <FilterChips<LogType | "all"> label={t("help.activity.filter")} value={kind} onChange={setKind} choices={choices} />
          {shown.length === 0 ? <p className="muted-color">{t("help.activity.none.filter")}</p> : null}
          <ol className="activity-list" aria-label={t("help.activity.title")}>
            {shown.map((entry, index) => (
              <li key={`${entry.timestamp}-${index}`} className="activity-line" data-kind={entry.type}>
                <span className="activity-time num">{entry.timestamp}</span>
                <span className="activity-kind">
                  <StatusPill tone={KIND_TONE[entry.type]}>{t(KIND_WORDS[entry.type])}</StatusPill>
                </span>
                <span className="activity-text">{entry.message}</span>
              </li>
            ))}
          </ol>
        </>
      )}
    </section>
  );
}

const ANSWERS: Array<{ icon: LucideIcon; tone: IconTone; title: StringKey; body: StringKey }> = [
  { icon: ShieldCheck, tone: "good", title: "help.safe.title", body: "help.safe.body" },
  { icon: Undo2, tone: "accent", title: "help.undo.title", body: "help.undo.body" },
  { icon: MemoryStick, tone: "neutral", title: "help.card.title", body: "help.card.body" },
];

export function HelpView({ logs, openWalkthrough, openSettings, openExternal }: HelpViewProps) {
  return (
    <section className="view settings-view help-view fade-in">
      <PageHeader title={t("help.title")} subtitle={t("help.subtitle")} />

      <section className="help-answers" aria-labelledby="help-answers">
        <h2 id="help-answers">{t("help.answers.title")}</h2>
        <div className="help-cards">
          {ANSWERS.map(({ icon, tone, title, body }) => (
            <article key={title} className="help-card">
              <IconTile icon={icon} tone={tone} />
              <h3>{t(title)}</h3>
              <p>{t(body)}</p>
            </article>
          ))}
        </div>
        <div className="button-row compact-row">
          <Button icon={<LifeBuoy size={16} aria-hidden="true" />} onClick={openWalkthrough}>
            {t("settings.walkthrough")}
          </Button>
          <Button icon={<Settings size={16} aria-hidden="true" />} onClick={openSettings}>
            {t("help.openSettings")}
          </Button>
        </div>
      </section>

      <SettingsCard id="help-pages" icon={Compass} title={t("help.pages.title")}>
        <dl className="help-pages">
          {PAGES.map(([name, text, Icon]) => (
            <div key={name} className="help-page">
              <IconTile icon={Icon} />
              <dt>{t(name)}</dt>
              <dd>{t(text)}</dd>
            </div>
          ))}
        </dl>
      </SettingsCard>

      <SettingsCard id="help-names" icon={Tags} title={t("help.names.title")}>
        <p>{t("help.names.lead")}</p>
        <p>{t("help.names.body")}</p>
        <p className="muted-color">{t("help.names.privacy")}</p>
      </SettingsCard>

      <Activity logs={logs} />

      <SettingsCard id="help-support" icon={Coffee} title={t("help.support.title")} help={t("help.support.body")}>
        <div className="button-row compact-row">
          <Button icon={<Coffee size={16} aria-hidden="true" />} onClick={() => openExternal("https://venmo.com/ItsYourBoyRoy")}>
            {t("help.support.open")}
          </Button>
        </div>
      </SettingsCard>
    </section>
  );
}
