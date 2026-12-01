// ./src/views/SettingsView.tsx
/** Settings: appearance, the app's own updates, the names of extra content, and the folders where the app keeps its own files. */
import { useEffect, useState } from "react";
import { Copy, FolderOpen, LifeBuoy } from "lucide-react";
import { t } from "../i18n";
import type { StringKey } from "../i18n";
import { PageHeader, PathValue, ThemeChoiceControl } from "../components/ui";
import { toUiError, useGamesApi } from "../api/gamesApi";
import type { AppUpdateInfo, AppUpdateResult, NamesStatus, UiError } from "../api/types";
import { Disclosure, ErrorPanel, InlineLoader } from "../components/kit";
import type { ThemeChoice } from "../theme";
import type { PathConfig, UiSettings } from "../app-types";

interface SettingsViewProps {
  themeChoice: ThemeChoice;
  setThemeChoice: (choice: ThemeChoice) => void;
  setShowWalkthrough: (value: boolean) => void;
  uiSettings: UiSettings;
  saveUiSettings: (partial: Partial<UiSettings>, successMessage?: string) => Promise<UiSettings>;
  pathConfig: PathConfig | null;
  choosePath: (key: keyof PathConfig) => void;
  copyToClipboard: (value: string, label: string) => void;
  openPathInManager: (value: string) => void;
  /** The start-up check found a newer version (quiet notice); null when nothing was found. */
  availableUpdate?: AppUpdateInfo | null;
}

const OLD_POLICY_KEY = "ssm.updatePolicy";

/**
 * The old "check for updates automatically" switch lived in this browser's local storage (inside the game update policy) and nothing
 * read it. Its value moves once into the engine's `update_check` setting, then it is removed from the stored policy.
 */
function takeOldAutoCheck(): boolean | undefined {
  try {
    const raw = window.localStorage.getItem(OLD_POLICY_KEY);
    window.localStorage.removeItem("ssm.updateCheck");
    if (!raw) return undefined;
    const policy = JSON.parse(raw) as Record<string, unknown>;
    if (typeof policy.auto !== "boolean") return undefined;
    const value = policy.auto;
    delete policy.auto;
    window.localStorage.setItem(OLD_POLICY_KEY, JSON.stringify(policy));
    return value;
  } catch {
    return undefined;
  }
}

/**
 * The app's own updates. A check only reads release information; an install needs a click and the version the person was shown.
 * Where the app cannot replace itself (a package, a read-only folder, an unsupported system) the engine's own words say why and
 * what to do instead of an Install button. "Check automatically" is the one `update_check` setting (default on).
 */
function UpdatesSection({ uiSettings, saveUiSettings, notice }: Pick<SettingsViewProps, "uiSettings" | "saveUiSettings"> & { notice: AppUpdateInfo | null }) {
  const api = useGamesApi();
  const [version, setVersion] = useState("");
  const [found, setFound] = useState<AppUpdateInfo | null>(null);
  const [checking, setChecking] = useState(false);
  const [installing, setInstalling] = useState(false);
  const [progress, setProgress] = useState<string | null>(null);
  const [result, setResult] = useState<AppUpdateResult | null>(null);
  const [error, setError] = useState<UiError | null>(null);
  const info = found ?? notice;
  const auto = uiSettings.update_check ?? true;

  useEffect(() => {
    let live = true;
    api.appVersion().then((v) => live && setVersion(v), () => undefined);
    const old = takeOldAutoCheck();
    if (old !== undefined) void saveUiSettings({ update_check: old }).catch(() => undefined);
    return () => {
      live = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [api]);

  const check = async () => {
    setChecking(true);
    setError(null);
    setResult(null);
    try {
      setFound(await api.checkAppUpdate());
    } catch (raw) {
      setError(toUiError(raw));
    } finally {
      setChecking(false);
    }
  };

  const install = async () => {
    if (!info?.latestVersion) return;
    setInstalling(true);
    setError(null);
    setProgress(t("settings.updates.progress"));
    try {
      setResult(await api.applyAppUpdate(info.latestVersion, (p) => setProgress(p.message)));
    } catch (raw) {
      setError(toUiError(raw));
    } finally {
      setInstalling(false);
      setProgress(null);
    }
  };

  const canInstall = Boolean(info?.newer && info.install.kind === "portable" && info.install.canUpdateItself && info.hasChecksums);
  const status = result
    ? result.updated
      ? t(result.restartRequired ? "settings.updates.installed" : "settings.updates.installedNoRestart", { from: result.from ?? version, to: result.to ?? "" })
      : t("settings.updates.nothing")
    : progress
      ? progress
      : checking
        ? t("settings.updates.checking")
        : info === null
          ? ""
          : info.state === "unavailable"
            ? t("settings.updates.unavailable")
            : info.newer
              ? t("settings.updates.available", { version: info.latestVersion ?? "" })
              : t("settings.updates.current");

  return (
    <section className="section" aria-labelledby="settings-updates">
      <h2 id="settings-updates">{t("settings.updates.title")}</h2>
      <p>{version || info?.currentVersion ? t("settings.updates.version", { version: version || info?.currentVersion || "" }) : t("settings.updates.versionUnknown")}</p>
      <p aria-live="polite" className="muted-color">
        {checking || installing ? <InlineLoader label={status} /> : status}
      </p>
      {info?.newer && !result ? (
        <>
          {info.notes ? (
            <div className="drawer-note">
              <strong>{t("settings.updates.notes")}</strong>
              <pre className="details-box">{info.notes}</pre>
            </div>
          ) : null}
          {!canInstall ? (
            <div className="plan-notes" data-tone="warn">
              <p>{info.install.reason ?? (info.hasChecksums ? t("settings.updates.cannot") : t("settings.updates.noChecksums"))}</p>
              {info.install.whatToDo ? <p>{info.install.whatToDo}</p> : null}
            </div>
          ) : null}
        </>
      ) : null}
      {result?.verifyHint ? (
        <Disclosure label={t("settings.updates.verify")}>
          <pre className="details-box">{result.verifyHint}</pre>
        </Disclosure>
      ) : null}
      {error ? <ErrorPanel error={error} onRetry={() => void check()} /> : null}
      <div className="button-row">
        <button type="button" className="btn-secondary" onClick={() => void check()} disabled={checking || installing}>
          {t("settings.updates.check")}
        </button>
        {canInstall && !result ? (
          <button type="button" className="btn-primary" onClick={() => void install()} disabled={installing}>
            {t("settings.updates.install")}
          </button>
        ) : null}
      </div>
      <label className="switch-row">
        <input type="checkbox" checked={auto} onChange={(e) => void saveUiSettings({ update_check: e.target.checked }).catch(() => undefined)} /> {t("settings.updates.auto")}
      </label>
      <p className="drawer-note">{t("settings.updates.autoHint")}</p>
    </section>
  );
}

/**
 * "Look up game and extra names online": off by default. The card keeps no names for extra content, so with this on the engine reads one
 * public list of titles and keeps a copy on this computer (see docs/FORMATS.md, "Names of extras"). Nothing about the card or the person is sent.
 */
function NamesSection({ uiSettings, saveUiSettings }: Pick<SettingsViewProps, "uiSettings" | "saveUiSettings">) {
  const api = useGamesApi();
  const on = uiSettings.online_names === true;
  const [status, setStatus] = useState<NamesStatus | null>(null);
  const [looking, setLooking] = useState(false);
  useEffect(() => {
    let live = true;
    api.namesStatus().then((s) => live && setStatus(s), () => undefined);
    return () => {
      live = false;
    };
  }, [api, on]);
  const lookAgain = async () => {
    setLooking(true);
    try {
      setStatus(await api.refreshNames(true));
    } catch {
      /* the hint below says what is on this computer */
    } finally {
      setLooking(false);
    }
  };
  const toggle = (value: boolean) => {
    void saveUiSettings({ online_names: value })
      .then(() => (value ? api.refreshNames() : undefined))
      .then((s) => s && setStatus(s))
      .catch(() => undefined);
  };
  const line = !on || !status ? t("settings.names.state.off") : status.state === "cached" || status.state === "fresh" || status.state === "checked" ? (status.state !== "cached" ? t("settings.names.state.checked", { count: status.titlesKnown }) : (status.ageDays ?? 0) >= 1 ? t("settings.names.state.cached", { count: status.titlesKnown, days: status.ageDays ?? 0 }) : t("settings.names.state.cached_today", { count: status.titlesKnown })) : t(`settings.names.state.${status.state}` as StringKey);
  return (
    <section className="section" aria-labelledby="settings-names">
      <h2 id="settings-names">{t("settings.names.title")}</h2>
      <label className="switch-row">
        <input type="checkbox" checked={on} onChange={(e) => toggle(e.target.checked)} /> {t("settings.names.label")}
      </label>
      <p className="drawer-note">{t("settings.names.hint")}</p>
      <p className="drawer-note" aria-live="polite">
        {line}
      </p>
      {on ? (
        <div className="button-row">
          <button type="button" className="btn-secondary" onClick={() => void lookAgain()} disabled={looking}>
            {looking ? t("settings.names.looking") : t("settings.names.again")}
          </button>
        </div>
      ) : null}
    </section>
  );
}

export function SettingsView({ themeChoice, setThemeChoice, setShowWalkthrough, uiSettings, saveUiSettings, pathConfig, choosePath, copyToClipboard, openPathInManager, availableUpdate = null }: SettingsViewProps) {
  const pathCards = pathConfig ? ([["data_root", "settings.path.data", "settings.path.data.help"]] as const) : [];

  return (
    <section className="view view-narrow fade-in">
      <PageHeader title={t("settings.title")} subtitle={t("settings.subtitle")} />

      <section className="section" aria-labelledby="settings-appearance">
        <h2 id="settings-appearance">{t("settings.appearance.title")}</h2>
        <p className="muted-color">{t("settings.appearance.help")}</p>
        <ThemeChoiceControl choice={themeChoice} onChange={setThemeChoice} />
        <div className="button-row">
          <button className="btn-secondary" onClick={() => setShowWalkthrough(true)}>
            <LifeBuoy size={16} aria-hidden="true" />
            {t("settings.walkthrough")}
          </button>
        </div>
      </section>

      <UpdatesSection uiSettings={uiSettings} saveUiSettings={saveUiSettings} notice={availableUpdate} />

      <NamesSection uiSettings={uiSettings} saveUiSettings={saveUiSettings} />

      <section className="section" aria-labelledby="settings-folders">
        <h2 id="settings-folders">{t("settings.folders.title")}</h2>
        {pathCards.map(([key, label, helper]) => (
          <div key={key} className="path-row">
            <div className="path-row-head">
              <div>
                <h3>{t(label)}</h3>
                <small>{t(helper)}</small>
              </div>
              <div className="button-row">
                <button className="btn-ghost icon-only" onClick={() => copyToClipboard(pathConfig?.[key as keyof PathConfig] as string, t(label))} title={t("settings.copy")} aria-label={`${t("settings.copy")}: ${t(label)}`}>
                  <Copy size={16} aria-hidden="true" />
                </button>
                <button className="btn-ghost icon-only" onClick={() => openPathInManager(pathConfig?.[key as keyof PathConfig] as string)} title={t("settings.open")} aria-label={`${t("settings.open")}: ${t(label)}`}>
                  <FolderOpen size={16} aria-hidden="true" />
                </button>
                <button className="btn-secondary" onClick={() => choosePath(key as keyof PathConfig)}>
                  {t("settings.browse")}
                </button>
              </div>
            </div>
            <PathValue path={pathConfig?.[key as keyof PathConfig] as string} />
          </div>
        ))}
      </section>
    </section>
  );
}
