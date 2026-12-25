// ./src/App.tsx
/**
 * Root React shell for Switch SD Manager.
 * Run through Vite/Tauri; owns the sidebar (what the product does, in order: My SD, Homebrew, Firmware, Games, Card care, then Settings and Help),
 * the global activity log that Help shows, initialization and the first-run setup.
 */
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { CircleQuestionMark, Menu, Settings, X } from "lucide-react";
import { invoke } from "@tauri-apps/api/core";
import { CARE_NAV, GamesRoutes, isGameTab, MAIN_NAV, WORK_NAV } from "./views/games/GamesShell";
import { AppActionsProvider } from "./hooks/useAppActions";
import type { NavEntry } from "./views/games/GamesShell";
import { CardSwitcher } from "./views/games/CardSwitcher";
import { useGames } from "./views/games/GamesContext";
import { useQueueCount } from "./views/games/useQueueCount";
import { usePageTitle } from "./utils/pageTitle";
import { t } from "./i18n";
import { shouldUseMock, useGamesApi } from "./api/gamesApi";
import { chooseFolder } from "./api/folderPicker";
import { createSetupController } from "./api/setupApi";
import type { AppUpdateInfo } from "./api/types";
import { SetupModal } from "./components/SetupModal";
import { NativeBehaviours } from "./components/native";
import type { ActiveTab, LogEntry, LogType, ProgressPayload } from "./app-types";
import { HelpView, ScreenSuspense, SettingsView, useWarmScreens } from "./views/lazyScreens";
import { useUiSettings } from "./hooks/useUiSettings";
import { useWorkspace } from "./hooks/useWorkspace";
import { useMotionRoot } from "./hooks/useMotionRoot";
import { useNavIndicator } from "./hooks/useNavIndicator";
import { useScreenDirection } from "./hooks/useScreenDirection";
import { useSources } from "./hooks/useSources";
import { useCommandLayers } from "./hooks/useCommandLayers";
import { ShortcutLayer } from "./components/palette/ShortcutLayer";
import { ShellSlotsProvider, StatusBar } from "./components/shell";
import { buildCommands } from "./lib/commands";
import { requestGamesCheck } from "./lib/gamesCheckRequest";
import { focusMainView } from "./lib/pageFocus";

import "./App.css";

function App() {
  const [activeTab, setActiveTab] = useState<ActiveTab>("mysd");
  const [logs, setLogs] = useState<LogEntry[]>([]);
  const [navOpen, setNavOpen] = useState(false);
  // The fixed bars of the frame: the page bar above the content and the status bar's activity area. Pages draw into them (components/shell), once they exist.
  const [pageBarSlot, setPageBarSlot] = useState<HTMLElement | null>(null);
  const [activitySlot, setActivitySlot] = useState<HTMLElement | null>(null);
  const mainRef = useRef<HTMLElement>(null);
  const slots = useMemo(() => ({ pageBar: pageBarSlot, activity: activitySlot }), [pageBarSlot, activitySlot]);
  const gamesApi = useGamesApi();
  const { card: selectedCard, cards, selectCard, refreshCards, updateCounts } = useGames();
  usePageTitle(activeTab);
  // Motion (docs/UX.md 8.18): which way a new screen travels in, the sliding pill behind the current row, the hidden-window switch and the pointer spotlight.
  useMotionRoot();
  const direction = useScreenDirection(activeTab);
  const waiting = useQueueCount(activeTab);
  // The Games entry carries the number of updates the games plan found for the chosen card (it appears once that plan has been read).
  const gameUpdates = selectedCard ? (updateCounts[selectedCard.id] ?? 0) : 0;
  const [availableUpdate, setAvailableUpdate] = useState<AppUpdateInfo | null>(null);
  const goTo = (tab: ActiveTab) => {
    setActiveTab(tab);
    setNavOpen(false);
  };
  const navRef = useNavIndicator<HTMLElement>(activeTab, `${navOpen}:${waiting > 0}`);
  const initializationStarted = useRef(false);
  // Another page starts at its top (the content is the one thing that scrolls, and it is kept between pages).
  useEffect(() => {
    if (mainRef.current) mainRef.current.scrollTop = 0;
  }, [activeTab]);

  const addLog = useCallback((message: string, type: LogType = "info") => {
    setLogs((prev) => [...prev, { message, type, timestamp: new Date().toLocaleTimeString() }].slice(-250));
  }, []);

  // 1. Core domain hooks: appearance and first-run state, the app's own folders, the first-run sources choice.
  const uiSettingsHook = useUiSettings(addLog);
  const { uiSettings, saveUiSettings, themeChoice, setThemeChoice, showWalkthrough, setShowWalkthrough, loadUiSettings } = uiSettingsHook;
  const { pathConfig, loadPaths, choosePath } = useWorkspace(addLog);
  const { restoreDefaultSources, importSourcesFromFile } = useSources(addLog);

  // 2. First-run setup (card, keys, folders, sources): applies each choice as it is made.
  const setupController = useMemo(() => createSetupController(), []);
  const [setupRerun, setSetupRerun] = useState(false);

  // 3. Initialization and subscriptions
  const init = useCallback(async () => {
    if (initializationStarted.current) {
      return;
    }
    initializationStarted.current = true;
    await loadUiSettings();
    await loadPaths();
  }, [loadPaths, loadUiSettings]);

  useEffect(() => {
    void init();
  }, [init]);

  // The start-up check found a newer version: a quiet notice on Settings, never a popup and never an install.
  useEffect(() => gamesApi.subscribeAppUpdate((info) => info.newer && setAvailableUpdate(info)), [gamesApi]);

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
  }, [addLog]);

  // 4. Handlers shared by Settings and Help
  const completeWalkthrough = async () => {
    await saveUiSettings({ walkthrough_completed: true });
    setShowWalkthrough(false);
    setSetupRerun(false);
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

  const navButton = ({ id, label, icon: Icon, preview }: NavEntry) => (
    <button key={id} type="button" className="nav-item" aria-current={activeTab === id ? "page" : undefined} onClick={() => goTo(id)}>
      <Icon size={20} aria-hidden="true" />
      <span className="nav-label">
        {t(label)}
        {preview ? <span className="kit-badge">{t("nav.preview")}</span> : null}
      </span>
      {id === "games" && gameUpdates > 0 ? (
        <span key={gameUpdates} className="count-badge" aria-label={t("nav.update.count", { count: gameUpdates })}>
          {gameUpdates}
        </span>
      ) : null}
      {id === "queue" && waiting > 0 ? (
        <span key={waiting} className="count-badge" aria-label={t("nav.queue.count", { count: waiting })}>
          {waiting}
        </span>
      ) : null}
      {id === "settings" && availableUpdate ? (
        <span className="kit-badge" data-tone="accent" title={t("settings.updates.noticeFor", { version: availableUpdate.latestVersion ?? "" })}>
          {t("settings.updates.notice")}
        </span>
      ) : null}
    </button>
  );
  const SETTINGS: NavEntry = { id: "settings", label: "nav.settings", icon: Settings };
  const HELP: NavEntry = { id: "help", label: "nav.help", icon: CircleQuestionMark };

  // Screens other than My SD load on demand and are warmed while the app is idle; the keyboard layer (the command palette and the shortcuts) only moves around.
  useWarmScreens();
  const layers = useCommandLayers();
  const commands = buildCommands({
    navEntries: [...MAIN_NAV, ...CARE_NAV.items, WORK_NAV, SETTINGS, HELP],
    activeTab,
    goTo: (tab) => {
      goTo(tab);
      focusMainView();
    },
    waiting,
    cards,
    cardId: selectedCard?.id ?? null,
    selectCard,
    refreshCards: () => void refreshCards(),
    themeChoice,
    setThemeChoice: (choice) => void setThemeChoice(choice),
    openHelp: layers.openHelp,
    openPalette: layers.openPalette,
    // The Games screen opens on the first window of the check; the person still presses Start.
    checkGames: () => {
      requestGamesCheck();
      goTo("games");
      focusMainView();
    },
  });

  // What the content area shows. It is drawn only once the frame's bars exist, so a page never draws its bar or its loading strip in the wrong place first.
  const content = (
    <>
      {isGameTab(activeTab) ? (
        <AppActionsProvider value={{ openBackups: () => goTo("backups"), openFolder: (path) => void openPathInManager(path) }}>
          <GamesRoutes tab={activeTab} setTab={setActiveTab} />
        </AppActionsProvider>
      ) : null}

      {activeTab === "settings" && (
        <ScreenSuspense screen="settings">
          <SettingsView
            themeChoice={themeChoice}
            setThemeChoice={(choice) => void setThemeChoice(choice)}
            setShowWalkthrough={openSetupAgain}
            uiSettings={uiSettings}
            saveUiSettings={saveUiSettings}
            pathConfig={pathConfig}
            choosePath={choosePath}
            copyToClipboard={copyToClipboard}
            openPathInManager={openPathInManager}
            availableUpdate={availableUpdate}
          />
        </ScreenSuspense>
      )}

      {activeTab === "help" && (
        <ScreenSuspense screen="help">
          <HelpView logs={logs} openWalkthrough={() => openSetupAgain(true)} openSettings={() => setActiveTab("settings")} openExternal={(url) => void openExternal(url)} />
        </ScreenSuspense>
      )}
    </>
  );

  return (
    <NativeBehaviours screen={activeTab} scope={selectedCard?.id ?? null} onShowGames={() => goTo("games")}>
    <ShellSlotsProvider value={slots}>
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
              {navOpen ? <X size={18} aria-hidden="true" /> : <Menu size={18} aria-hidden="true" />}
              {t("nav.menu")}
            </button>
          </div>

          <div className="sidebar-body" id="sidebar-body">
            <CardSwitcher openHealth={() => { goTo("cardhealth"); focusMainView(); }} />
            <nav className="sidebar-nav" aria-label={t("nav.main")} ref={navRef}>
              <span className="nav-indicator" aria-hidden="true" />
              <div className="nav-list">
                {MAIN_NAV.map(navButton)}
                <section className="nav-section" role="group" aria-label={t(CARE_NAV.label)}>
                  <p className="nav-section-label">{t(CARE_NAV.label)}</p>
                  {CARE_NAV.items.map(navButton)}
                </section>
                {waiting > 0 || activeTab === WORK_NAV.id ? navButton(WORK_NAV) : null}
              </div>
              <div className="sidebar-foot">
                {navButton(SETTINGS)}
                {navButton(HELP)}
              </div>
            </nav>
          </div>
        </aside>

        <div className="workspace">
          <div className="page-bar-slot" ref={setPageBarSlot} />
          <main className="main-content" ref={mainRef}>
            <div className="content-frame" data-direction={direction}>
              <div id="main-view" tabIndex={-1} />
              {slots.pageBar && slots.activity ? content : null}
            </div>
          </main>
        </div>

        <StatusBar waiting={waiting} activityRef={setActivitySlot} />

        <ShortcutLayer commands={commands} layers={layers} blocked={showWalkthrough && !shouldUseMock()} />

        <SetupModal
          open={showWalkthrough && !shouldUseMock()}
          rerun={setupRerun}
          controller={setupController}
          browse={chooseFolder}
          useStarter={restoreDefaultSources}
          importFile={importSourcesFromFile}
          onChanged={() => {
            void loadPaths();
          }}
          onFinish={() => void completeWalkthrough()}
          onScan={() => {
            void completeWalkthrough();
            setActiveTab("mysd");
          }}
        />
      </div>
    </ShellSlotsProvider>
    </NativeBehaviours>
  );
}

export default App;
