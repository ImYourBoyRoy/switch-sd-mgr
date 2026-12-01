// ./src/views/HelpView.tsx
/** Help: what each page is for, the short answers about safety and undo, why some extras have no name, and Activity (what the app did in this session). */
import { Coffee, LifeBuoy, Settings } from "lucide-react";
import { t } from "../i18n";
import type { StringKey } from "../i18n";
import { PageHeader } from "../components/ui";
import type { LogEntry, LogType } from "../app-types";

interface HelpViewProps {
  /** What the app did in this session, oldest first. */
  logs: LogEntry[];
  openWalkthrough: () => void;
  openSettings: () => void;
  openExternal: (url: string) => void;
}

const PAGES: Array<[StringKey, StringKey]> = [
  ["nav.mysd", "help.pages.mysd"],
  ["nav.homebrew", "help.pages.homebrew"],
  ["nav.system", "help.pages.system"],
  ["nav.games", "help.pages.games"],
  ["nav.section.care", "help.pages.care"],
];

const KIND_WORDS: Record<LogType, StringKey> = {
  info: "help.activity.info",
  success: "help.activity.success",
  warn: "help.activity.warn",
  error: "help.activity.error",
};

/** What the app did in this session, in order. It stays on this computer and is empty when the app starts. */
function Activity({ logs }: { logs: LogEntry[] }) {
  return (
    <section className="section" aria-labelledby="help-activity">
      <div className="panel-header">
        <div>
          <h2 id="help-activity">{t("help.activity.title")}</h2>
          <small>{t("help.activity.lead")}</small>
        </div>
      </div>
      {logs.length === 0 ? (
        <p className="muted-color">{t("help.activity.empty")}</p>
      ) : (
        <ol className="activity-list" aria-label={t("help.activity.title")}>
          {logs.map((entry, index) => (
            <li key={`${entry.timestamp}-${index}`} className="activity-line" data-kind={entry.type}>
              <span className="activity-time num">{entry.timestamp}</span>
              <span className="activity-kind">{t(KIND_WORDS[entry.type])}</span>
              <span className="activity-text">{entry.message}</span>
            </li>
          ))}
        </ol>
      )}
    </section>
  );
}

export function HelpView({ logs, openWalkthrough, openSettings, openExternal }: HelpViewProps) {
  return (
    <section className="view view-narrow fade-in">
      <PageHeader title={t("help.title")} subtitle={t("help.subtitle")} />

      <section className="section" aria-labelledby="help-pages">
        <h2 id="help-pages">{t("help.pages.title")}</h2>
        <dl className="help-pages">
          {PAGES.map(([name, text]) => (
            <div key={name}>
              <dt>{t(name)}</dt>
              <dd>{t(text)}</dd>
            </div>
          ))}
        </dl>
      </section>

      <section className="section" aria-labelledby="help-answers">
        <h2 id="help-answers">{t("help.answers.title")}</h2>
        <h3>{t("help.safe.title")}</h3>
        <p>{t("help.safe.body")}</p>
        <h3>{t("help.undo.title")}</h3>
        <p>{t("help.undo.body")}</p>
        <h3>{t("help.card.title")}</h3>
        <p>{t("help.card.body")}</p>
        <div className="button-row compact-row">
          <button type="button" className="btn-secondary" onClick={openWalkthrough}>
            <LifeBuoy size={16} aria-hidden="true" />
            {t("settings.walkthrough")}
          </button>
          <button type="button" className="btn-secondary" onClick={openSettings}>
            <Settings size={16} aria-hidden="true" />
            {t("help.openSettings")}
          </button>
        </div>
      </section>

      <section className="section" aria-labelledby="help-names">
        <h2 id="help-names">{t("help.names.title")}</h2>
        <p>{t("help.names.lead")}</p>
        <p>{t("help.names.body")}</p>
        <p>{t("help.names.privacy")}</p>
      </section>

      <Activity logs={logs} />

      <section className="section" aria-labelledby="help-support">
        <h2 id="help-support">{t("help.support.title")}</h2>
        <p>{t("help.support.body")}</p>
        <div className="button-row compact-row">
          <button type="button" className="btn-secondary" onClick={() => openExternal("https://venmo.com/ItsYourBoyRoy")}>
            <Coffee size={16} aria-hidden="true" />
            {t("help.support.open")}
          </button>
        </div>
      </section>
    </section>
  );
}
