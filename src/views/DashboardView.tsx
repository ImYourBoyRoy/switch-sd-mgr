// ./src/views/DashboardView.tsx
/**
 * Dashboard view for target selection, workspace status, update planning, and
 * post-install actions. Receives domain operations from the root shell.
 */
import { Download, Folder, RefreshCcw, Search, Settings, ShieldCheck, Sparkles, Wrench, Copy, FolderOpen, Check, Layers, CheckCircle2 } from "lucide-react";
import { EmptyStateCard, PathValue, StatCard, ProgressPanel } from "../components/ui";
import type {
  DetectedStorageTarget,
  InstallPlanResponse,
  PathConfig,
  PostInstallSummary,
  SummaryCardData,
  UiSettings,
  WorkspaceValidation,
} from "../app-types";

interface DashboardViewProps {
  storageTargets: DetectedStorageTarget[];
  loadStorageTargets: () => void;
  selectDetectedTarget: (path: string) => void;
  selectDetectedRcmTarget: (path: string) => void;
  openDetectedTarget: (path: string) => void;
  ejectDetectedTarget: (path: string) => void;
  showSafeEjectReminder: boolean;
  dismissSafeEjectReminder: () => void;
  pathConfig: PathConfig | null;
  uiSettings: UiSettings;
  stats: {
    total: number;
    totalSources: number;
    installed: number;
    updateCount: number;
    notInstalled: number;
  };
  summaryCards: SummaryCardData[];
  isSearching: boolean;
  isUpdating: boolean;
  fetchUpdates: () => void;
  runPlannedUpdate: (mode: "all" | "updates") => void;
  syncCustomStuff: () => void;
  applyPostInstallActions: () => void;
  workspaceValidation: WorkspaceValidation | null;
  loadWorkspaceValidation: () => void;
  resetManifest: () => void;
  setActiveTab: (tab: "settings" | "logs" | "updates" | "sources") => void;
  openStarterSources: () => void;
  installPlanAll: InstallPlanResponse | null;
  installPlanUpdates: InstallPlanResponse | null;
  lastPostInstallSummary: PostInstallSummary | null;
  copyToClipboard: (value: string, label: string) => void;
  openPathInManager: (value: string) => void;
  progress: {
    stage: string;
    message: string;
    source_id?: string;
    current?: number;
    total?: number;
  } | null;
}

export function DashboardView({
  storageTargets,
  loadStorageTargets,
  selectDetectedTarget,
  selectDetectedRcmTarget,
  openDetectedTarget,
  ejectDetectedTarget,
  showSafeEjectReminder,
  dismissSafeEjectReminder,
  pathConfig,
  uiSettings,
  stats,
  summaryCards,
  isSearching,
  isUpdating,
  fetchUpdates,
  runPlannedUpdate,
  syncCustomStuff,
  applyPostInstallActions,
  workspaceValidation,
  loadWorkspaceValidation,
  resetManifest,
  setActiveTab,
  openStarterSources,
  installPlanAll,
  installPlanUpdates,
  lastPostInstallSummary,
  copyToClipboard,
  openPathInManager,
  progress,
}: DashboardViewProps) {
  const highlightMode = stats.installed === 0 && stats.total > 0 ? "all" : stats.updateCount > 0 ? "updates" : "scan";

  const isSelectedSd = (targetPath: string) => {
    if (!pathConfig?.sd_root) return false;
    const p1 = targetPath.toLowerCase().replace(/[\\/]+$/, "");
    const p2 = pathConfig.sd_root.toLowerCase().replace(/[\\/]+$/, "");
    return p1 === p2;
  };

  const isSelectedRcm = (targetPath: string) => {
    if (!pathConfig?.rcm_root) return false;
    const p1 = targetPath.toLowerCase().replace(/[\\/]+$/, "");
    const p2 = pathConfig.rcm_root.toLowerCase().replace(/[\\/]+$/, "");
    return p1 === p2;
  };

  const getTargetItemClass = (targetPath: string) => {
    const isSd = isSelectedSd(targetPath);
    const isRcm = isSelectedRcm(targetPath);
    if (isSd && isRcm) return "detected-target-item selected-both";
    if (isSd) return "detected-target-item selected-sd";
    if (isRcm) return "detected-target-item selected-rcm";
    return "detected-target-item";
  };

  return (
    <section className="view fade-in">
      <ProgressPanel progress={progress} isUpdating={isUpdating} isSearching={isSearching} />
      {!!storageTargets.length && (
        <section className="detected-targets-card elevated-card">
          <div className="panel-header">
            <div>
              <h3>Detected storage targets</h3>
              <small>Best-effort removable media detection. Pick one when you want to work directly on a mounted SD card or connected RCM Loader dongle.</small>
            </div>
            <button className="btn-secondary" onClick={loadStorageTargets} title="Refresh detected storage targets">
              <RefreshCcw size={16} />
              Refresh
            </button>
          </div>
          <div className="detected-target-list">
            {storageTargets.map((target) => {
              const isSd = isSelectedSd(target.path);
              const isRcm = isSelectedRcm(target.path);
              return (
                <article key={target.path} className={getTargetItemClass(target.path)}>
                  <div>
                    <div style={{ display: "flex", alignItems: "center", gap: "8px", flexWrap: "wrap" }}>
                      <strong style={{ fontSize: "15px" }}>{target.label}</strong>
                      {isSd && (
                        <span className="target-badge badge-sd" title="Active SD Card Target">
                          <FolderOpen size={11} />
                          Active SD
                        </span>
                      )}
                      {isRcm && (
                        <span className="target-badge badge-rcm" title="Active Boot Bin Target">
                          <ShieldCheck size={11} />
                          Active Boot Bin
                        </span>
                      )}
                      {target.kind === "rcm_loader" && (
                        <span className="target-badge badge-detected" title="RCM Loader Dongle layout detected">
                          <Layers size={11} />
                          RCM Loader Drive
                        </span>
                      )}
                    </div>
                    <small style={{ marginTop: "4px", display: "block", color: "var(--muted)" }}>
                      {target.reason} · <code style={{ color: "var(--accent-strong)", background: "rgba(255,255,255,0.03)", padding: "2px 4px", borderRadius: "4px" }}>{target.path}</code>
                    </small>
                  </div>
                  <div className="button-row compact-row">
                    <button
                      className={isSd ? "btn-primary" : "btn-secondary"}
                      onClick={() => selectDetectedTarget(target.path)}
                      title="Use as your Switch SD card target path"
                      style={{ padding: "8px 12px", borderRadius: "12px", fontSize: "13px" }}
                    >
                      {isSd ? (
                        <>
                          <Check size={14} />
                          Active SD
                        </>
                      ) : (
                        "Use as SD target"
                      )}
                    </button>
                    <button
                      className={isRcm ? "btn-success" : "btn-secondary"}
                      onClick={() => selectDetectedRcmTarget(target.path)}
                      title="Use as your Boot Bin / RCMLoader target path"
                      style={{ padding: "8px 12px", borderRadius: "12px", fontSize: "13px" }}
                    >
                      {isRcm ? (
                        <>
                          <Check size={14} />
                          Active Boot Bin
                        </>
                      ) : (
                        "Use as Boot Bin target"
                      )}
                    </button>
                    <button className="btn-ghost" onClick={() => openDetectedTarget(target.path)} style={{ padding: "8px 12px", borderRadius: "12px", fontSize: "13px" }}>
                      Open
                    </button>
                    {target.can_eject && (
                      <button className="btn-ghost" onClick={() => ejectDetectedTarget(target.path)} style={{ padding: "8px 12px", borderRadius: "12px", fontSize: "13px" }}>
                        Eject
                      </button>
                    )}
                  </div>
                </article>
              );
            })}
          </div>
        </section>
      )}

      {showSafeEjectReminder && (
        <div className="reminder-banner elevated-card">
          <ShieldCheck size={16} />
          <span>Remember to safely eject your SD card after installs or post-install actions.</span>
          <button className="btn-ghost" onClick={dismissSafeEjectReminder}>
            Dismiss
          </button>
        </div>
      )}

      <section className="hero-panel elevated-card compact-hero">
        <div className="hero-copy">
          <span className="eyebrow">
            <Sparkles size={15} />
            Clean setup + maintenance
          </span>
          <h1>Switch environment manager</h1>
          <p className="subtitle">
            Build a clean SD from scratch, maintain an existing card, mirror payload bins only when you want them,
            and handle config changes locally or over SSH without visual clutter.
          </p>
          <div className="hero-meta">
            <div className="hero-meta-item">
              <span>Active mode</span>
              <strong>{pathConfig?.target_mode === "portable" ? "Local workspace" : "Mounted target"}</strong>
            </div>
            <div className="hero-meta-item">
              <span>Payload output</span>
              <strong>{uiSettings.payload_output_enabled ? "Enabled" : "Disabled"}</strong>
            </div>
            <div className="hero-meta-item">
              <span>Tracked sources</span>
              <strong>{stats.total}</strong>
            </div>
          </div>
        </div>
        <div className="hero-action-stack">
          <div className="hero-action-group elevated-subcard">
            <div className="hero-action-head">
              <strong>Setup + refresh</strong>
              <small>
                {stats.total === 0
                  ? "Start by adding or restoring source definitions, then run a scan."
                  : stats.installed === 0
                    ? "Fresh setup detected. Install all is the fastest clean-start path."
                    : stats.updateCount > 0
                      ? "Updates are ready. Install updates keeps the card current without reinstalling everything."
                      : "Scan again anytime to refresh package metadata and install status."}
              </small>
            </div>
            <div className="hero-actions hero-actions-primary">
              <button
                className={highlightMode === "scan" ? "btn-primary" : "btn-secondary"}
                disabled={isSearching}
                onClick={fetchUpdates}
                title="Resolve package metadata and refresh install status"
              >
                {isSearching ? <RefreshCcw size={16} className="spin" /> : <Search size={16} />}
                Check for updates
              </button>
              <button
                className={highlightMode === "all" ? "btn-primary" : "btn-secondary"}
                disabled={!installPlanAll?.total_count || isUpdating}
                onClick={() => runPlannedUpdate("all")}
                title="Install missing packages and update outdated ones in the smart core-first order"
              >
                <Download size={16} />
                Install all
              </button>
              <button
                className={highlightMode === "updates" ? "btn-primary" : "btn-secondary"}
                disabled={!installPlanUpdates?.total_count || isUpdating}
                onClick={() => runPlannedUpdate("updates")}
                title="Update only already-installed packages"
              >
                <Download size={16} />
                Install updates
              </button>
            </div>
            {installPlanAll?.phase_summary.some((phase) => phase.phase === "core_cfw" || phase.phase === "bootloader") && (
              <small className="inline-helper">Core packages still queue first: Atmosphere before Hekate, then everything else.</small>
            )}
          </div>
          <div className="hero-action-group elevated-subcard">
            <div className="hero-action-head">
              <strong>Finish + personalize</strong>
              <small>Run these after Atmosphere and Hekate are in place so defaults and custom files land last.</small>
            </div>
            <div className="hero-actions hero-actions-secondary">
              <button className="btn-secondary" onClick={syncCustomStuff} title="Apply advanced override files after installs">
                <Folder size={16} />
                Apply post-install files
              </button>
              <button className="btn-secondary" onClick={applyPostInstallActions} title="Apply defaults, then your post-install file overrides">
                <Wrench size={16} />
                Run post-install actions
              </button>
            </div>
          </div>
        </div>
      </section>

      <div className="stats-grid compact-stats-grid">
        <StatCard label="Sources" value={stats.totalSources} hint="Tracked release definitions" />
        <StatCard label="Installed" value={stats.installed} hint="Confirmed on active target" />
        <StatCard label="Updates" value={stats.updateCount} hint="Ready to apply now" />
        <StatCard label="Not Installed" value={stats.notInstalled} hint="Available but not deployed" />
      </div>

      <div className="summary-grid compact-summary-grid">
        {summaryCards.map(({ label, value, description, icon: Icon, action, actionLabel, isPath }) => (
          <div key={label} className="summary-card elevated-card">
            <div className="summary-card-top">
              <div className="summary-card-label">
                <Icon size={16} />
                <span>{label}</span>
              </div>
              <div className="button-row compact-row end-row tighter-actions">
                {isPath && (
                  <>
                    <button className="btn-ghost icon-only" title={`Copy ${label}`} onClick={() => copyToClipboard(value, label)}>
                      <Copy size={15} />
                    </button>
                    <button className="btn-ghost icon-only" title={`Open ${label}`} onClick={() => openPathInManager(value)}>
                      <FolderOpen size={15} />
                    </button>
                  </>
                )}
                <button className="btn-ghost" onClick={action}>
                  {actionLabel}
                </button>
              </div>
            </div>
            <div className="summary-card-value">
              {isPath ? <PathValue path={value} /> : <p className="summary-copy">{value}</p>}
            </div>
            <small className="summary-card-note">{description}</small>
          </div>
        ))}
      </div>

      {stats.totalSources === 0 ? (
        <EmptyStateCard
          title="No sources yet"
          description="Choose a starter path, import an existing JSON file, or add sources one by one before you run the first scan."
          actions={
            <div className="button-row compact-row">
              <button className="btn-primary" onClick={openStarterSources}>
                Choose source setup
              </button>
              <button className="btn-secondary" onClick={() => setActiveTab("sources")}>
                Open sources
              </button>
            </div>
          }
        />
      ) : (
        <div className="panel-grid dashboard-grid compact-dashboard-grid">
          <section className="panel elevated-card">
            <div className="panel-header">
              <div>
                <h3>Workspace health</h3>
                <small>Portable integrity, manifest hygiene, and tracked file checks.</small>
              </div>
            </div>
            <ul className="detail-list">
              {workspaceValidation?.issues.length ? (
                workspaceValidation.issues.map((issue) => <li key={issue}>{issue}</li>)
              ) : (
                <li>No portable workspace issues detected.</li>
              )}
            </ul>
            <div className="button-row compact-row">
              <button className="btn-secondary" onClick={loadWorkspaceValidation}>
                <RefreshCcw size={16} />
                Refresh
              </button>
              <button className="btn-danger" onClick={resetManifest}>
                Reset manifest
              </button>
            </div>
          </section>

          <section className="panel elevated-card">
            <div className="panel-header">
              <div>
                <h3>Next steps</h3>
                <small>Use this as a quick checklist instead of a long workflow description.</small>
              </div>
            </div>
            <ul className="detail-list compact-list">
              <li>Pick an SD target, then scan sources.</li>
              <li>Run Install all for a clean setup, or Install updates for maintenance.</li>
              <li>Finish with post-install actions after Atmosphere and Hekate land.</li>
            </ul>
            <div className="button-row compact-row">
              <button className="btn-secondary" onClick={() => setActiveTab("settings")}>
                <Settings size={16} />
                Open settings
              </button>
              <button className="btn-secondary" onClick={applyPostInstallActions}>
                <Wrench size={16} />
                Run post-install actions
              </button>
            </div>
          </section>

          <section className="panel elevated-card compact-plan-panel">
            <div className="panel-header">
              <div>
                <h3>Install plan</h3>
                <small>Install all runs Atmosphere first, Hekate next, then everything else.</small>
              </div>
            </div>
            <div className="phase-plan">
              {isSearching ? (
                <div className="empty-inline-spinner" style={{ display: "flex", alignItems: "center", gap: "8px", color: "var(--muted)" }}>
                  <div className="spinner theme-color" style={{ width: "16px", height: "16px" }} />
                  <span style={{ fontSize: "0.85rem" }}>Scanning active target...</span>
                </div>
              ) : (
                <>
                  {(installPlanAll?.phase_summary || []).map((phase) => (
                    <div key={phase.phase} className="phase-chip">
                      <span>{phase.label}</span>
                      <strong>{phase.count}</strong>
                    </div>
                  ))}
                  {!installPlanAll?.phase_summary.length && (
                    <p className="empty-inline">Everything is already installed and current.</p>
                  )}
                </>
              )}
            </div>
            <div className="plan-preview-list compact compact-plan-list">
              {isSearching ? (
                <div style={{ padding: "16px 0", textAlign: "center", color: "var(--muted-strong)", fontSize: "0.85rem" }}>
                  Determining recommended install sequence...
                </div>
              ) : (
                (installPlanAll?.entries || []).slice(0, 5).map((entry, index) => (
                  <div key={entry.id} className="plan-preview-item">
                    <span>{index + 1}</span>
                    <div>
                      <strong>{entry.name}</strong>
                      <small>
                        {entry.phase_label} · {entry.status.replace(/_/g, " ")}
                      </small>
                    </div>
                  </div>
                ))
              )}
            </div>
            {lastPostInstallSummary && (
              <div className="post-install-summary" style={{ marginTop: "1rem" }}>
                <div style={{ display: "flex", alignItems: "center", gap: "8px" }}>
                  <CheckCircle2 size={16} style={{ color: "#2ecc71" }} />
                  <strong style={{ fontSize: "0.9rem" }}>Post-install actions complete!</strong>
                </div>
                <small style={{ color: "var(--muted)", display: "block", marginTop: "2px" }}>
                  {lastPostInstallSummary.defaults_enforced} config target(s) updated ·{" "}
                  {lastPostInstallSummary.override_files_applied} override file(s) applied
                </small>

                {lastPostInstallSummary.applied_files && lastPostInstallSummary.applied_files.length > 0 && (
                  <details style={{ marginTop: "10px", width: "100%" }}>
                    <summary style={{ fontSize: "0.78rem", color: "var(--accent)", cursor: "pointer", userSelect: "none", outline: "none" }}>
                      View applied overrides ({lastPostInstallSummary.applied_files.length})
                    </summary>
                    <div style={{ maxHeight: "150px", overflowY: "auto", marginTop: "6px", display: "flex", flexDirection: "column", gap: "4px" }}>
                      {lastPostInstallSummary.applied_files.map((file, idx) => (
                        <div key={idx} style={{ fontSize: "0.72rem", fontFamily: "var(--font-mono)", color: "var(--text-strong)", padding: "4px 8px", background: "rgba(255,255,255,0.03)", borderRadius: "6px", border: "1px solid rgba(255,255,255,0.04)" }}>
                          {file}
                        </div>
                      ))}
                    </div>
                  </details>
                )}
              </div>
            )}
          </section>
        </div>
      )}
    </section>
  );
}
