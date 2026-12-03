// ./src/views/SettingsView.tsx
/**
 * Settings: a list of sections on the left and the groups on the right (one column on a narrow window), each setting on one row with its control beside its
 * label. Appearance; Cards and keys (the key file in use, run setup again); Game names and pictures (the database's one-line state, its two switches);
 * Updates and downloads (the app's own updates); Folders and storage (the data folder, what the app keeps and a safe way to free it); About.
 */
import { useEffect, useState } from "react";
import { Copy, FolderOpen } from "lucide-react";
import { t } from "../i18n";
import { PageHeader, PathValue } from "../components/ui";
import { toUiError, useGamesApi } from "../api/gamesApi";
import type { AppUpdateInfo, AppUpdateResult, KeyFile, UiError } from "../api/types";
import { Button, Disclosure, ErrorPanel, InlineLoader, SettingRow, SettingsGroup, SettingsNav, StatusPill, ThemePicker } from "../components/kit";
import type { ThemeChoice } from "../theme";
import type { PathConfig, UiSettings } from "../app-types";
import { useGames } from "./games/GamesContext";
import { daysWords } from "./games/NamesDbPanel";
import { StoragePanel } from "./StoragePanel";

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
  /** Opens My SD, where the Game names list has its panel. */
  openMySd?: () => void;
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

  const current = !checking && !installing && !result && info !== null && info.state !== "unavailable" && !info.newer;
  const ready = !result && Boolean(info?.newer);
  return (
    <>
      <SettingRow label={version || info?.currentVersion ? t("settings.updates.version", { version: version || info?.currentVersion || "" }) : t("settings.updates.versionUnknown")} hint={status ? <span aria-live="polite">{checking || installing ? <InlineLoader label={status} /> : status}</span> : undefined}>
        {current ? <StatusPill tone="good">{t("settings.updates.pill.current")}</StatusPill> : null}
        {ready ? <StatusPill tone="accent">{t("settings.updates.pill.available")}</StatusPill> : null}
        <Button onClick={() => void check()} disabled={checking || installing}>
          {t("settings.updates.check")}
        </Button>
        {canInstall && !result ? (
          <Button variant="primary" onClick={() => void install()} disabled={installing}>
            {t("settings.updates.install")}
          </Button>
        ) : null}
      </SettingRow>
      {info?.newer && !result ? (
        <SettingRow>
          <div className="setting-wide">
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
          </div>
        </SettingRow>
      ) : null}
      {result?.verifyHint ? (
        <SettingRow>
          <Disclosure label={t("settings.updates.verify")}>
            <pre className="details-box">{result.verifyHint}</pre>
          </Disclosure>
        </SettingRow>
      ) : null}
      {error ? (
        <SettingRow>
          <div className="setting-wide">
            <ErrorPanel error={error} onRetry={() => void check()} />
          </div>
        </SettingRow>
      ) : null}
      <SettingRow label={t("settings.updates.auto")}>
        <input type="checkbox" aria-label={t("settings.updates.auto")} checked={auto} onChange={(e) => void saveUiSettings({ update_check: e.target.checked }).catch(() => undefined)} />
      </SettingRow>
    </>
  );
}

/** The Game names database has its own panel on My SD (status and update); Settings holds its two switches and says how it stands. */
function NamesSection({ openMySd }: { openMySd?: () => void }) {
  const { namesDb, changeNamesDb } = useGames();
  const line = namesDb && namesDb.state === "ready" ? t("settings.names.state", { count: namesDb.entries.toLocaleString(), when: daysWords(namesDb.ageDays) }) : namesDb ? t("settings.names.none") : null;
  return (
    <>
      <SettingRow label={t("settings.names.title")} hint={line ? <span aria-live="polite">{line}</span> : undefined}>
        {openMySd ? <Button onClick={openMySd}>{t("settings.names.open")}</Button> : null}
      </SettingRow>
      {namesDb ? (
        <>
          <SettingRow label={t("settings.names.keep")}>
            <input type="checkbox" aria-label={t("settings.names.keep")} checked={namesDb.keepUpToDate} onChange={(e) => void changeNamesDb({ keepUpToDate: e.target.checked })} />
          </SettingRow>
          <SettingRow label={t("settings.names.pictures")} hint={t("settings.names.pictures.hint")}>
            <input type="checkbox" aria-label={t("settings.names.pictures")} checked={namesDb.fetchPictures} onChange={(e) => void changeNamesDb({ fetchPictures: e.target.checked })} />
          </SettingRow>
        </>
      ) : null}
    </>
  );
}

/** The key file the app uses by default: where it came from and which console it belongs to (a short code, never a key). Each console has its own. */
function KeyFileSection() {
  const api = useGamesApi();
  const { card } = useGames();
  const [file, setFile] = useState<KeyFile | null>(null);
  useEffect(() => {
    let live = true;
    api.keyFile(card?.id).then(
      (found) => live && setFile(found),
      () => live && setFile({ found: false, source: null, consoleFingerprint: null }),
    );
    return () => {
      live = false;
    };
  }, [api, card?.id]);
  const source = file?.source === "card_file" ? "settings.keys.card" : file?.source === "workspace" ? "settings.keys.workspace" : file?.source === "environment" ? "settings.keys.environment" : file?.source === "home_folder" ? "settings.keys.home_folder" : null;
  if (file === null) return null;
  if (file.found && source) {
    return (
      <SettingRow label={t("settings.keys.title")} hint={<span className="num">{file.consoleFingerprint ? t(source, { code: file.consoleFingerprint }) : t("settings.keys.nocode")}</span>}>
        {file.newestGeneration ? <span className="setting-value">{t("settings.keys.generation", { generation: file.newestGeneration.toUpperCase() })}</span> : null}
      </SettingRow>
    );
  }
  return <SettingRow label={t("settings.keys.none.what")} hint={`${t("settings.keys.none.safe")} ${t("settings.keys.none.next")}`} />;
}

const SECTIONS = [
  { id: "settings-appearance", label: "settings.appearance.title" },
  { id: "settings-cards", label: "settings.cards.title" },
  { id: "settings-names", label: "settings.names.group" },
  { id: "settings-updates", label: "settings.updates.title" },
  { id: "settings-folders", label: "settings.folders.title" },
  { id: "settings-about", label: "settings.about.title" },
] as const;

export function SettingsView({ themeChoice, setThemeChoice, setShowWalkthrough, uiSettings, saveUiSettings, pathConfig, choosePath, copyToClipboard, openPathInManager, availableUpdate = null, openMySd }: SettingsViewProps) {
  const [version, setVersion] = useState("");
  const api = useGamesApi();
  useEffect(() => {
    let live = true;
    api.appVersion().then((v) => live && setVersion(v), () => undefined);
    return () => {
      live = false;
    };
  }, [api]);
  const nav = SECTIONS.map((s) => ({ id: s.id, label: t(s.label) }));
  const dataFolder = pathConfig?.data_root;
  return (
    <section className="view settings-view fade-in">
      <PageHeader title={t("settings.title")} subtitle={t("settings.subtitle")} />
      <div className="settings-layout">
        <SettingsNav items={nav} />
        <div className="settings-main">
          <SettingsGroup id="settings-appearance" title={t("settings.appearance.title")}>
            <SettingRow label={t("settings.theme.label")}>
              <ThemePicker choice={themeChoice} onChange={setThemeChoice} />
            </SettingRow>
          </SettingsGroup>

          <SettingsGroup id="settings-cards" title={t("settings.cards.title")}>
            <KeyFileSection />
            <SettingRow label={t("settings.setup.label")}>
              <Button onClick={() => setShowWalkthrough(true)}>{t("settings.walkthrough")}</Button>
            </SettingRow>
          </SettingsGroup>

          <SettingsGroup id="settings-names" title={t("settings.names.group")}>
            <NamesSection openMySd={openMySd} />
          </SettingsGroup>

          <SettingsGroup id="settings-updates" title={t("settings.updates.title")}>
            <UpdatesSection uiSettings={uiSettings} saveUiSettings={saveUiSettings} notice={availableUpdate} />
          </SettingsGroup>

          <SettingsGroup id="settings-folders" title={t("settings.folders.title")}>
            {dataFolder ? (
              <SettingRow label={t("settings.path.data")} hint={<PathValue path={dataFolder} />}>
                <button className="btn-ghost icon-only" onClick={() => copyToClipboard(dataFolder, t("settings.path.data"))} title={t("settings.copy")} aria-label={`${t("settings.copy")}: ${t("settings.path.data")}`}>
                  <Copy size={16} aria-hidden="true" />
                </button>
                <button className="btn-ghost icon-only" onClick={() => openPathInManager(dataFolder)} title={t("settings.open")} aria-label={`${t("settings.open")}: ${t("settings.path.data")}`}>
                  <FolderOpen size={16} aria-hidden="true" />
                </button>
                <Button onClick={() => choosePath("data_root")}>{t("settings.browse")}</Button>
              </SettingRow>
            ) : null}
            <StoragePanel openPathInManager={openPathInManager} />
          </SettingsGroup>

          <SettingsGroup id="settings-about" title={t("settings.about.title")}>
            <SettingRow label={t("settings.about.name")} hint={version ? t("settings.about.version", { version }) : undefined}>
              <span className="setting-value">{t("settings.about.licence")}</span>
            </SettingRow>
          </SettingsGroup>
        </div>
      </div>
    </section>
  );
}
