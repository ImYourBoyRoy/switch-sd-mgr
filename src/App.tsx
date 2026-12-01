// ./src/App.tsx
/**
 * Root React shell for Switch SD Manager.
 * Run through Vite/Tauri; owns navigation composition, initialization ordering,
 * global progress/log subscriptions, and coordination between domain hooks.
 */
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { ChevronDown, ChevronRight, Folder, HardDrive, Palette } from "lucide-react";
import { GAME_NAV_GROUPS, GamesRoutes, isGameTab, PRIMARY_NAV, WORK_NAV } from "./views/games/GamesShell";
import { CardSwitcher } from "./views/games/CardSwitcher";
import { useGames } from "./views/games/GamesContext";
import { useQueueCount } from "./views/games/useQueueCount";
import { usePageTitle } from "./utils/pageTitle";
import { ConfirmDialog } from "./components/kit";
import { t } from "./i18n";
import { shouldUseMock, useGamesApi } from "./api/gamesApi";
import { chooseFolder } from "./api/folderPicker";
import { createSetupController } from "./api/setupApi";
import type { AppUpdateInfo } from "./api/types";
import { SourceEditorModal } from "./components/SourceEditorModal";
import { StarterSourcesModal } from "./components/StarterSourcesModal";
import { SetupModal } from "./components/SetupModal";
import { StructuredConfigPreviewModal } from "./components/StructuredConfigPreviewModal";
import { RawConfigDiffModal } from "./components/RawConfigDiffModal";
import { RawSourcesModal } from "./components/RawSourcesModal";
import type {
  ActiveTab,
  HomebrewMeta,
  LogEntry,
  LogType,
  ProgressPayload,
  SourceRecord,
  SummaryCardData,
} from "./app-types";
import { emptySource } from "./source-utils";
import { DashboardView } from "./views/DashboardView";
import { UpdatesView } from "./views/UpdatesView";
import { SourcesView } from "./views/SourcesView";
import { SettingsView } from "./views/SettingsView";
import { HelpView } from "./views/HelpView";
import { ConfigView } from "./views/ConfigView";
import { FirmwareView } from "./views/FirmwareView";
import { AppsView } from "./views/AppsView";
import { CatalogView } from "./views/CatalogView";
import { RemoteView } from "./views/RemoteView";
import { LogsView } from "./views/LogsView";
import { UtilitiesView } from "./views/UtilitiesView";

// Custom Hooks and Utilities
import { buildStructuredConfigChanges, buildTextDiff } from "./utils/diff";
import { useUiSettings } from "./hooks/useUiSettings";
import { useWorkspace } from "./hooks/useWorkspace";
import { useSources } from "./hooks/useSources";
import { useConfigs } from "./hooks/useConfigs";
import { useUpdates } from "./hooks/useUpdates";
import { useSsh } from "./hooks/useSsh";

import "./App.css";

/** The older tool screens, kept intact and reachable under "Advanced" until their replacements are finished (docs/DESIGN_SD_CARE.md section 16). Plain text rows, no icons. */
const toolNavItems = [
  { id: "dashboard", label: "tools.dashboard" },
  { id: "updates", label: "tools.updates" },
  { id: "apps", label: "tools.apps" },
  { id: "catalog", label: "tools.catalog" },
  { id: "firmware", label: "nav.system" },
  { id: "sources", label: "tools.sources" },
  { id: "config", label: "tools.config" },
  { id: "remote", label: "tools.ssh" },
  { id: "utilities", label: "tools.utilities" },
  { id: "logs", label: "tools.logs" },
] as const;

function App() {
  const [activeTab, setActiveTab] = useState<ActiveTab>("mysd");
  const [logs, setLogs] = useState<LogEntry[]>([]);
  const [toolsOpen, setToolsOpen] = useState(false);
  const [navOpen, setNavOpen] = useState(false);
  const [confirmingReset, setConfirmingReset] = useState(false);
  const gamesApi = useGamesApi();
  const { card: selectedCard, updateCounts } = useGames();
  usePageTitle(activeTab);
  const waiting = useQueueCount(activeTab);
  // The sidebar's number is how many game updates the games plan found for the chosen card (not the older tool screens' count of app updates).
  const gameUpdates = selectedCard ? (updateCounts[selectedCard.id] ?? 0) : 0;
  const [availableUpdate, setAvailableUpdate] = useState<AppUpdateInfo | null>(null);
  const toolsShown = toolsOpen || toolNavItems.some((i) => i.id === activeTab);
  const goTo = (tab: ActiveTab) => {
    setActiveTab(tab);
    setNavOpen(false);
  };
  const [globalBlacklist, setGlobalBlacklist] = useState("");
  const [initComplete, setInitComplete] = useState(false);
  const [progress, setProgress] = useState<ProgressPayload | null>(null);
  const logRef = useRef<HTMLDivElement>(null);
  const initializationStarted = useRef(false);

  const addLog = (message: string, type: LogType = "info") => {
    setLogs((prev) =>
      [...prev, { message, type, timestamp: new Date().toLocaleTimeString() }].slice(-250),
    );
  };

  // 1. Core Domain Custom Hooks
  const uiSettingsHook = useUiSettings(addLog);
  const { theme, uiSettings, setUiSettings, saveUiSettings, themeChoice, setThemeChoice, showWalkthrough, setShowWalkthrough, loadUiSettings } = uiSettingsHook;

  const workspaceHook = useWorkspace(addLog);
  const { pathConfig, workspaceValidation, storageTargets, loadPaths, loadWorkspaceValidation, loadStorageTargets, choosePath, savePaths, wipeTargets } = workspaceHook;

  const [homebrew, setHomebrew] = useState<Record<string, HomebrewMeta>>({});
  const loadHomebrew = useCallback(
    async () => setHomebrew(await invoke("cmd_get_installed_homebrew")),
    [],
  );

  const sourcesHook = useSources(addLog, async () => {
    await updatesHook.loadInstallPlans();
  });
  const {
    sources,
    filteredSourceQuery,
    setFilteredSourceQuery,
    selectedSourceIds,
    setSelectedSourceIds,
    sourceDraft,
    setSourceDraft,
    editingSourceId,
    setEditingSourceId,
    showSourceEditor,
    setShowSourceEditor,
    rawSources,
    setRawSources,
    showRawEditor,
    setShowRawEditor,
    showStarterSourcesModal,
    setShowStarterSourcesModal,
    starterChoicePrompted,
    filteredSources,
    loadSources,
    saveSource,
    parseSourceUrl,
    saveRawSources,
    openRawSources,
    restoreDefaultSources,
    importSourcesFromFile,
    bulkDeleteSources,
  } = sourcesHook;

  const updatesHook = useUpdates(addLog, loadSources, loadWorkspaceValidation, loadHomebrew, setProgress);
  const {
    updateQuery,
    setUpdateQuery,
    installPlanAll,
    installPlanUpdates,
    isSearching,
    isUpdating,
    showSafeEjectReminder,
    setShowSafeEjectReminder,
    lastPostInstallSummary,
    stats,
    updates,
    filteredUpdates,
    groupedUpdates,
    fetchUpdates,
    runUpdate,
    runRemoteUpdate,
    runPlannedUpdate,
    syncCustomStuff,
    applyPostInstallActions,
    resetManifest,
  } = updatesHook;

  const configsHook = useConfigs(addLog, uiSettings.backup_before_config_apply);
  const {
    manageableConfigs,
    selectedConfigId,
    currentConfig,
    setCurrentConfig,
    originalConfig,
    rawConfigContent,
    setRawConfigContent,
    originalRawConfig,
    missingConfig,
    isConfigLoading,
    configPreviewMode,
    setConfigPreviewMode,
    loadConfigs,
    selectConfig,
    saveStructuredConfig,
    saveRawConfig,
    createMissingConfig,
  } = configsHook;

  const sshHook = useSsh(addLog);
  const {
    sshHost,
    setSshHost,
    sshUser,
    setSshUser,
    sshPass,
    setSshPass,
    trustNewHost,
    setTrustNewHost,
    isSshConnected,
    remoteRoot,
    setRemoteRoot,
    remotePath,
    setRemotePath,
    remoteConfig,
    setRemoteConfig,
    connectSsh,
    readRemote,
    writeRemote,
  } = sshHook;

  // 2. Computed Diffs
  const structuredConfigChanges = useMemo(
    () => buildStructuredConfigChanges(originalConfig, currentConfig),
    [currentConfig, originalConfig],
  );

  const rawConfigDiff = useMemo(
    () => buildTextDiff(originalRawConfig, rawConfigContent),
    [originalRawConfig, rawConfigContent],
  );

  // 3. First-run setup (card, keys, folders, sources): applies each choice as it is made.
  const setupController = useMemo(() => createSetupController(), []);
  const [setupRerun, setSetupRerun] = useState(false);

  // 4. Initialization and Subscriptions
  const loadGlobalBlacklist = useCallback(
    async () => {
      setGlobalBlacklist((await invoke<string[]>("cmd_get_global_blacklist")).join("\n"));
    },
    [],
  );

  const init = useCallback(async () => {
    if (initializationStarted.current) {
      return;
    }
    initializationStarted.current = true;
    try {
      await loadUiSettings();
      await loadPaths();
      await loadWorkspaceValidation();
      await loadSources();
      await loadConfigs();
      await loadGlobalBlacklist();
      await loadStorageTargets();
      await fetchUpdates();
      await loadHomebrew();
    } finally {
      setInitComplete(true);
    }
  }, [
    fetchUpdates,
    loadConfigs,
    loadGlobalBlacklist,
    loadHomebrew,
    loadPaths,
    loadSources,
    loadStorageTargets,
    loadWorkspaceValidation,
    loadUiSettings,
  ]);

  useEffect(() => {
    void init();
  }, [init]);

  // The start-up check found a newer version: a quiet notice on Settings, never a popup and never an install.
  useEffect(() => gamesApi.subscribeAppUpdate((info) => info.newer && setAvailableUpdate(info)), [gamesApi]);

  useEffect(() => {
    const handleContextMenu = (event: MouseEvent) => {
      const target = event.target as HTMLElement | null;
      if (target?.closest("input, textarea, [contenteditable='true']")) {
        return;
      }
      event.preventDefault();
    };
    document.addEventListener("contextmenu", handleContextMenu);
    return () => document.removeEventListener("contextmenu", handleContextMenu);
  }, []);

  useEffect(() => {
    if (logRef.current) {
      logRef.current.scrollTop = logRef.current.scrollHeight;
    }
  }, [logs]);

  useEffect(() => {
    if (initComplete && !showWalkthrough && !starterChoicePrompted.current && sources.length === 0) {
      setShowStarterSourcesModal(true);
      starterChoicePrompted.current = true;
    }
  }, [initComplete, setShowStarterSourcesModal, sources.length, showWalkthrough, starterChoicePrompted]);

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    void listen<ProgressPayload>("sd-updater://progress", (event) => {
      const msgLower = event.payload.message.toLowerCase();
      let logType: LogType = "info";
      if (event.payload.stage === "error" || msgLower.includes("error") || msgLower.includes("failed")) {
        logType = "error";
      } else if (msgLower.includes("warn") || msgLower.includes("skip")) {
        logType = "warn";
      }
      addLog(event.payload.message, logType);
    }).then((fn) => {
      unlisten = fn;
    });
    return () => {
      unlisten?.();
    };
  }, []);

  // 5. Context UI Handlers and Composites
  const moveSourcePriority = async (source: SourceRecord, direction: "up" | "down") => {
    const currentIndex = sources.findIndex((item) => item.id === source.id);
    if (currentIndex < 0) {
      return;
    }
    const targetIndex = direction === "up" ? currentIndex - 1 : currentIndex + 1;
    if (targetIndex < 0 || targetIndex >= sources.length) {
      return;
    }
    const nextIds = [...sources.map((item) => item.id)];
    const [moved] = nextIds.splice(currentIndex, 1);
    nextIds.splice(targetIndex, 0, moved);
    await invoke("cmd_reorder_sources", { ids: nextIds });
    await loadSources();
    await updatesHook.loadInstallPlans();
    addLog(`${source.name} moved ${direction} in the source order.`, "success");
  };

  const reorderSources = async (draggedId: string, targetId: string) => {
    const currentIds = sources.map((item) => item.id);
    const draggedIndex = currentIds.indexOf(draggedId);
    const targetIndex = currentIds.indexOf(targetId);
    if (draggedIndex < 0 || targetIndex < 0 || draggedIndex === targetIndex) {
      return;
    }

    const nextIds = [...currentIds];
    const [moved] = nextIds.splice(draggedIndex, 1);
    nextIds.splice(targetIndex, 0, moved);

    await invoke("cmd_reorder_sources", { ids: nextIds });
    await loadSources();
    await updatesHook.loadInstallPlans();
    const draggedSource = sources.find((item) => item.id === draggedId);
    const targetSource = sources.find((item) => item.id === targetId);
    addLog(
      `Reordered ${draggedSource?.name || draggedId} around ${targetSource?.name || targetId}.`,
      "success",
    );
  };

  const openAddSourceEditor = () => {
    setSourceDraft(emptySource());
    setEditingSourceId(null);
    setShowSourceEditor(true);
  };

  const openEditSourceEditor = (source: SourceRecord) => {
    setEditingSourceId(source.id);
    setSourceDraft({
      ...source,
      blacklist: source.blacklist || [],
      payload_info: source.payload_info || { folder: "", pattern: "" },
      alt_source: source.alt_source || { type: "github_release", repo: "" },
    });
    setShowSourceEditor(true);
  };

  const deleteSourceById = async (id: string) => {
    await invoke("cmd_delete_source", { id });
    await loadSources();
    await updatesHook.loadInstallPlans();
    addLog(`Deleted source ${id}.`, "success");
  };

  const useDetectedTarget = async (path: string) => {
    await savePaths({ sd_root: path });
    addLog(`Using detected storage target ${path}.`, "success");
  };

  const useDetectedRcmTarget = async (path: string) => {
    await savePaths({ rcm_root: path });
    addLog(`Using detected RCM Loader target ${path}.`, "success");
  };

  const openDetectedTarget = async (path: string) => {
    await invoke("cmd_open_path_in_file_manager", { path });
  };

  const ejectDetectedTarget = async (path: string) => {
    try {
      await invoke("cmd_eject_storage_target", { path });
      addLog(`Ejected ${path}.`, "success");
      await loadStorageTargets();
    } catch (error) {
      addLog(`Could not eject ${path}: ${error}`, "warn");
    }
  };

  const saveGlobalBlacklist = async () => {
    const lines = globalBlacklist
      .split(/\r?\n/)
      .map((line) => line.trim())
      .filter(Boolean);
    await invoke("cmd_set_global_blacklist", { blacklist: lines });
    addLog("Global blacklist updated.", "success");
  };

  const completeWalkthrough = async () => {
    await saveUiSettings({ walkthrough_completed: true });
    setShowWalkthrough(false);
    setSetupRerun(false);
    // The setup already offered a sources choice (or the person skipped it on purpose): no second prompt right after it.
    starterChoicePrompted.current = true;
    addLog("Setup finished. You can run it again from Settings anytime.", "success");
  };

  const openSetupAgain = (value: boolean) => {
    setSetupRerun(true);
    setShowWalkthrough(value);
  };

  const openExternal = async (url: string) => {
    try {
      await invoke("cmd_open_external", { url });
    } catch (error) {
      addLog(`Failed to open ${url}: ${error}`, "error");
    }
  };

  const openPathInManager = async (path: string) => {
    try {
      await invoke("cmd_open_path_in_file_manager", { path });
    } catch (error) {
      addLog(`Failed to open ${path}: ${error}`, "error");
    }
  };

  const copyToClipboard = async (value: string, label: string) => {
    try {
      await navigator.clipboard.writeText(value);
      addLog(`Copied ${label}.`, "success");
    } catch (error) {
      addLog(`Failed to copy ${label}: ${error}`, "error");
    }
  };

  const summaryCards: SummaryCardData[] = [
    {
      label: pathConfig?.target_mode === "portable" ? "SD target" : "Mounted / custom SD target",
      value: pathConfig?.sd_root || "Loading active SD target...",
      description: "Packages and extracted files land here.",
      icon: HardDrive,
      action: () => choosePath("sd_root"),
      actionLabel: "Change",
      isPath: true,
    },
    {
      label: "Boot Bin path",
      value: pathConfig?.rcm_root || "Loading Boot Bin path...",
      description: uiSettings.payload_output_enabled
        ? "Optional payload mirror output is enabled."
        : "Payload mirroring is currently disabled.",
      icon: Folder,
      action: () => choosePath("rcm_root"),
      actionLabel: "Change",
      isPath: true,
    },
    {
      label: "Theme",
      value: theme === "dark" ? "Dark mode enabled" : "Light mode enabled",
      description: "Appearance follows your saved workspace preference.",
      icon: Palette,
      action: () => setActiveTab("settings"),
      actionLabel: "Open",
      isPath: false,
    },
  ];

  return (
    <>
    <a className="skip-link" href="#main-view">
      {t("a11y.skip")}
    </a>
    <div className="app-shell">
      <aside className="sidebar" data-open={navOpen}>
        <div className="sidebar-top">
          <div className="brand">
            <img src="/icon.svg" alt="" className="brand-logo" />
            <span className="brand-name">{t("app.name")}</span>
          </div>
          <button type="button" className="btn-secondary nav-toggle" aria-expanded={navOpen} aria-controls="sidebar-body" onClick={() => setNavOpen(!navOpen)}>
            {t("nav.menu")}
          </button>
        </div>

        <div className="sidebar-body" id="sidebar-body">
          <CardSwitcher />
          <nav className="sidebar-nav" aria-label={t("nav.main")}>
            <div className="nav-list">
              <button type="button" className="nav-item" aria-current={activeTab === PRIMARY_NAV.id ? "page" : undefined} onClick={() => goTo(PRIMARY_NAV.id)}>
                <span>{t(PRIMARY_NAV.label)}</span>
              </button>
              {GAME_NAV_GROUPS.map((group) => (
                <section key={group.id} className="nav-section" role="group" aria-label={t(group.label)}>
                  <p className="nav-section-label">{t(group.label)}</p>
                  {group.items.map(({ id, label }) => (
                    <button key={id} type="button" className="nav-item nav-section-item" aria-current={activeTab === id ? "page" : undefined} onClick={() => goTo(id)}>
                      <span>{t(label)}</span>
                      {id === "updategames" && gameUpdates > 0 ? <span className="count-badge" aria-label={t("nav.update.count", { count: gameUpdates })}>{gameUpdates}</span> : null}
                    </button>
                  ))}
                </section>
              ))}
              {waiting > 0 || activeTab === WORK_NAV.id ? (
                <button type="button" className="nav-item" aria-current={activeTab === WORK_NAV.id ? "page" : undefined} onClick={() => goTo(WORK_NAV.id)}>
                  <span>{t(WORK_NAV.label)}</span>
                  {waiting > 0 ? <span className="count-badge" aria-label={t("nav.queue.count", { count: waiting })}>{waiting}</span> : null}
                </button>
              ) : null}
              <div className="nav-divider" role="separator" />
              <button type="button" className="nav-item nav-group-toggle" aria-expanded={toolsShown} aria-controls="nav-tools-group" onClick={() => setToolsOpen(!toolsShown)}>
                <span>{t("nav.advanced")}</span>
                {toolsShown ? <ChevronDown size={16} aria-hidden="true" /> : <ChevronRight size={16} aria-hidden="true" />}
              </button>
              {toolsShown ? (
                <div id="nav-tools-group" className="nav-subgroup" role="group" aria-label={t("nav.toolsGroup")}>
                  {toolNavItems.map(({ id, label }) => (
                    <button key={id} type="button" className="nav-item nav-sub" aria-current={activeTab === id ? "page" : undefined} onClick={() => goTo(id)}>
                      <span>{t(label)}</span>
                      {id === "updates" && stats.updateCount ? <span className="count-badge">{stats.updateCount}</span> : null}
                    </button>
                  ))}
                </div>
              ) : null}
            </div>
            <div className="sidebar-foot">
              <button type="button" className="nav-item" aria-current={activeTab === "settings" ? "page" : undefined} onClick={() => goTo("settings")}>
                <span>{t("nav.settings")}</span>
                {availableUpdate ? <span className="kit-badge" data-tone="accent" title={t("settings.updates.noticeFor", { version: availableUpdate.latestVersion ?? "" })}>{t("settings.updates.notice")}</span> : null}
              </button>
              <button type="button" className="nav-item" aria-current={activeTab === "help" ? "page" : undefined} onClick={() => goTo("help")}>
                <span>{t("nav.help")}</span>
              </button>
            </div>
          </nav>
        </div>
      </aside>

      <main className="main-content">
        <div className="content-frame">
          <div id="main-view" tabIndex={-1} />
          {isGameTab(activeTab) ? <GamesRoutes tab={activeTab} setTab={setActiveTab} /> : null}
          {activeTab === "dashboard" && (
            <DashboardView
              progress={progress}
              storageTargets={storageTargets}
              loadStorageTargets={loadStorageTargets}
              selectDetectedTarget={useDetectedTarget}
              selectDetectedRcmTarget={useDetectedRcmTarget}
              openDetectedTarget={openDetectedTarget}
              ejectDetectedTarget={ejectDetectedTarget}
              showSafeEjectReminder={showSafeEjectReminder}
              dismissSafeEjectReminder={() => setShowSafeEjectReminder(false)}
              pathConfig={pathConfig}
              uiSettings={uiSettings}
              stats={{ ...stats, totalSources: sources.length }}
              summaryCards={summaryCards}
              isSearching={isSearching}
              isUpdating={isUpdating}
              fetchUpdates={fetchUpdates}
              runPlannedUpdate={runPlannedUpdate}
              syncCustomStuff={syncCustomStuff}
              applyPostInstallActions={applyPostInstallActions}
              workspaceValidation={workspaceValidation}
              loadWorkspaceValidation={loadWorkspaceValidation}
              resetManifest={() => setConfirmingReset(true)}
              setActiveTab={setActiveTab}
              openStarterSources={() => setShowStarterSourcesModal(true)}
              installPlanAll={installPlanAll}
              installPlanUpdates={installPlanUpdates}
              lastPostInstallSummary={lastPostInstallSummary}
              copyToClipboard={copyToClipboard}
              openPathInManager={openPathInManager}
            />
          )}

          {activeTab === "updates" && (
            <UpdatesView
              installPlanAll={installPlanAll}
              installPlanUpdates={installPlanUpdates}
              groupedUpdates={groupedUpdates}
              filteredUpdatesCount={filteredUpdates.length}
              updateQuery={updateQuery}
              setUpdateQuery={setUpdateQuery}
              isUpdating={isUpdating}
              isSearching={isSearching}
              runPlannedUpdate={runPlannedUpdate}
              runUpdate={runUpdate}
              fetchUpdates={fetchUpdates}
              openSources={() => setActiveTab("sources")}
              progress={progress}
              homebrew={homebrew}
            />
          )}

          {activeTab === "sources" && (
            <SourcesView
              allSources={sources}
              filteredSources={filteredSources}
              filteredSourceQuery={filteredSourceQuery}
              setFilteredSourceQuery={setFilteredSourceQuery}
              selectedSourceIds={selectedSourceIds}
              setSelectedSourceIds={setSelectedSourceIds}
              bulkDeleteSources={bulkDeleteSources}
              openRawSources={openRawSources}
              openAddSource={openAddSourceEditor}
              openEditSource={openEditSourceEditor}
              deleteSource={deleteSourceById}
              moveSourcePriority={(source, direction) => void moveSourcePriority(source, direction)}
              reorderSources={(draggedId, targetId) => reorderSources(draggedId, targetId)}
              openExternal={(url) => void openExternal(url)}
              openStarterSources={() => setShowStarterSourcesModal(true)}
            />
          )}

          {activeTab === "config" && (
            <ConfigView
              manageableConfigs={manageableConfigs}
              selectedConfigId={selectedConfigId}
              selectConfig={(id) => void selectConfig(id)}
              isConfigLoading={isConfigLoading}
              missingConfig={missingConfig}
              createMissingConfig={(mode) => void createMissingConfig(mode)}
              currentConfig={currentConfig}
              setCurrentConfig={setCurrentConfig}
              structuredConfigChanges={structuredConfigChanges}
              openStructuredPreview={() => setConfigPreviewMode("structured")}
              rawConfigContent={rawConfigContent}
              setRawConfigContent={setRawConfigContent}
              openRawPreview={() => setConfigPreviewMode("raw")}
              saveRawConfig={() => void saveRawConfig()}
            />
          )}

          {activeTab === "firmware" && (
            <FirmwareView
              openSettings={() => setActiveTab("settings")}
              openUpdates={() => setActiveTab("updates")}
              sdRoot={pathConfig?.sd_root || ""}
              allSources={sources}
            />
          )}

          {activeTab === "apps" && (
            <AppsView
              homebrew={homebrew}
              rescan={() => void loadHomebrew()}
              openSettings={() => setActiveTab("settings")}
              openUpdates={() => setActiveTab("updates")}
            />
          )}

          {activeTab === "catalog" && (
            <CatalogView
              updates={updates}
              sources={sources}
              homebrew={homebrew}
              isSearching={isSearching}
              isUpdating={isUpdating}
              runUpdate={(ids) => void runUpdate(ids)}
              fetchUpdates={() => void fetchUpdates()}
              progress={progress}
            />
          )}

          {activeTab === "remote" && (
            <RemoteView
              sdRoot={pathConfig?.sd_root || ""}
              sshHost={sshHost}
              setSshHost={setSshHost}
              sshUser={sshUser}
              setSshUser={setSshUser}
              sshPass={sshPass}
              setSshPass={setSshPass}
              trustNewHost={trustNewHost}
              setTrustNewHost={setTrustNewHost}
              allowUnrestrictedRemotePaths={sshHook.allowUnrestrictedRemotePaths}
              setAllowUnrestrictedRemotePaths={sshHook.setAllowUnrestrictedRemotePaths}
              isSshConnected={isSshConnected}
              connectSsh={() => void connectSsh()}
              remoteRoot={remoteRoot}
              setRemoteRoot={setRemoteRoot}
              installPlanAll={installPlanAll}
              installPlanUpdates={installPlanUpdates}
              isUpdating={isUpdating}
              runRemoteUpdate={(ids) => void runRemoteUpdate(ids, remoteRoot)}
              remotePath={remotePath}
              setRemotePath={setRemotePath}
              readRemote={() => void readRemote()}
              writeRemote={() => void writeRemote()}
              remoteConfig={remoteConfig}
              setRemoteConfig={setRemoteConfig}
            />
          )}

          {activeTab === "utilities" && (
            <UtilitiesView
              sdRoot={pathConfig?.sd_root || ""}
            />
          )}

          {activeTab === "settings" && (
            <SettingsView
              themeChoice={themeChoice}
              setThemeChoice={(choice) => void setThemeChoice(choice)}
              setShowWalkthrough={openSetupAgain}
              uiSettings={uiSettings}
              setUiSettings={setUiSettings}
              saveUiSettings={saveUiSettings}
              workspaceValidation={workspaceValidation}
              pathConfig={pathConfig}
              choosePath={choosePath}
              loadWorkspaceValidation={loadWorkspaceValidation}
              wipeTargets={wipeTargets}
              resetManifest={() => setConfirmingReset(true)}
              globalBlacklist={globalBlacklist}
              setGlobalBlacklist={setGlobalBlacklist}
              saveGlobalBlacklist={saveGlobalBlacklist}
              copyToClipboard={copyToClipboard}
              openPathInManager={openPathInManager}
              availableUpdate={availableUpdate}
            />
          )}

          {activeTab === "logs" && (
            <LogsView
              logs={logs}
              logRef={logRef}
              openUpdates={() => setActiveTab("updates")}
              openSources={() => setActiveTab("sources")}
            />
          )}

          {activeTab === "help" && (
            <HelpView
              openWalkthrough={() => openSetupAgain(true)}
              openSettings={() => setActiveTab("settings")}
              openExternal={(url) => void openExternal(url)}
            />
          )}
        </div>
      </main>

      {confirmingReset ? (
        <ConfirmDialog
          title={t("manifest.reset.title")}
          body={t("manifest.reset.body")}
          confirmLabel={t("manifest.reset.confirm")}
          requireText={t("settings.reset.word")}
          typeLabel={t("settings.maintenance.type", { word: t("settings.reset.word") })}
          onConfirm={() => {
            setConfirmingReset(false);
            void resetManifest();
          }}
          onCancel={() => setConfirmingReset(false)}
        />
      ) : null}

      <SourceEditorModal
        open={showSourceEditor}
        editingSourceId={editingSourceId}
        sourceDraft={sourceDraft}
        setSourceDraft={setSourceDraft}
        parseSourceUrl={parseSourceUrl}
        openExternal={(url) => void openExternal(url)}
        close={() => setShowSourceEditor(false)}
        saveSource={saveSource}
      />

      <StarterSourcesModal
        open={showStarterSourcesModal && !shouldUseMock()}
        close={() => setShowStarterSourcesModal(false)}
        startFresh={() => setShowStarterSourcesModal(false)}
        importLocal={importSourcesFromFile}
        useBundledDefaults={restoreDefaultSources}
        onScan={() => {
          setShowStarterSourcesModal(false);
          setActiveTab("updates");
        }}
      />

      <SetupModal
        open={showWalkthrough && !shouldUseMock()}
        rerun={setupRerun}
        controller={setupController}
        browse={chooseFolder}
        useStarter={restoreDefaultSources}
        importFile={importSourcesFromFile}
        onChanged={() => {
          void loadPaths();
          void loadWorkspaceValidation();
        }}
        onFinish={() => void completeWalkthrough()}
        onScan={() => {
          void completeWalkthrough();
          setActiveTab("updates");
        }}
      />

      <StructuredConfigPreviewModal
        open={configPreviewMode === "structured"}
        changes={structuredConfigChanges}
        close={() => setConfigPreviewMode(null)}
        save={() => void saveStructuredConfig(structuredConfigChanges)}
      />

      <RawConfigDiffModal
        open={configPreviewMode === "raw"}
        diff={rawConfigDiff}
        close={() => setConfigPreviewMode(null)}
        save={() => void saveRawConfig()}
      />

      <RawSourcesModal
        open={showRawEditor}
        rawSources={rawSources}
        setRawSources={setRawSources}
        close={() => setShowRawEditor(false)}
        save={() => void saveRawSources()}
      />
    </div>
    </>
  );
}

export default App;
