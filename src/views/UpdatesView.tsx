// ./src/views/UpdatesView.tsx
/** Install-plan queue and progress-aware CFW update controls. */
import { useState, useEffect, useMemo } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Download, RefreshCcw, Search, Gamepad2, Cpu, FileCode, Layers } from "lucide-react";
import { EmptyStateCard, PageHeader, ProgressPanel } from "../components/ui";
import type { GroupedUpdateSection, InstallPlanResponse, HomebrewMeta } from "../app-types";

interface UpdatesViewProps {
  installPlanAll: InstallPlanResponse | null;
  installPlanUpdates: InstallPlanResponse | null;
  groupedUpdates: GroupedUpdateSection[];
  filteredUpdatesCount: number;
  updateQuery: string;
  setUpdateQuery: (value: string) => void;
  isUpdating: boolean;
  isSearching: boolean;
  runPlannedUpdate: (mode: "all" | "updates") => void;
  runUpdate: (ids: string[]) => void;
  fetchUpdates: () => void;
  openSources: () => void;
  progress: {
    stage: string;
    message: string;
    source_id?: string;
    current?: number;
    total?: number;
  } | null;
  homebrew: Record<string, HomebrewMeta>;
}

function UpdateIcon({ iconPath, id, category }: { iconPath: string | null; id: string; category?: string }) {
  const [src, setSrc] = useState<string | null>(null);

  useEffect(() => {
    if (!iconPath) {
      setSrc(null);
      return;
    }

    const loadIcon = async () => {
      try {
        const bytes = await invoke<number[]>("cmd_get_icon", { name: iconPath });
        if (bytes && bytes.length > 0) {
          const uint8 = new Uint8Array(bytes);
          let binary = "";
          const len = uint8.byteLength;
          for (let i = 0; i < len; i++) {
            binary += String.fromCharCode(uint8[i]);
          }
          const base64 = window.btoa(binary);
          const ext = iconPath.toLowerCase().endsWith(".png") ? "png" : "jpeg";
          setSrc(`data:image/${ext};base64,${base64}`);
        }
      } catch {
        setSrc(null);
      }
    };

    void loadIcon();
  }, [iconPath]);

  if (src) {
    return <img src={src} alt="App Icon" className="update-icon-img" style={{ width: "32px", height: "32px", borderRadius: "var(--radius)", objectFit: "cover" }} />;
  }

  const catLower = (category || "").toLowerCase();
  if (catLower.includes("sysmodule") || id.startsWith("sys-")) {
    return <Cpu size={20} className="text-accent" style={{ opacity: 0.8 }} />;
  }
  if (catLower.includes("firmware") || id.includes("firmware")) {
    return <Layers size={20} className="text-accent" style={{ opacity: 0.8 }} />;
  }
  if (catLower.includes("config") || id.includes("config")) {
    return <FileCode size={20} className="text-accent" style={{ opacity: 0.8 }} />;
  }

  return <Gamepad2 size={20} className="muted-color" style={{ opacity: 0.7 }} />;
}

export function UpdatesView({
  installPlanAll,
  installPlanUpdates,
  groupedUpdates,
  filteredUpdatesCount,
  updateQuery,
  setUpdateQuery,
  isUpdating,
  isSearching,
  runPlannedUpdate,
  runUpdate,
  fetchUpdates,
  openSources,
  progress,
  homebrew,
}: UpdatesViewProps) {
  const hasAnyQueue = Boolean(installPlanAll?.entries.length);

  const matchedIcon = useMemo(() => {
    const map: Record<string, string> = {};
    Object.entries(homebrew).forEach(([path, meta]) => {
      if (meta.icon_path) {
        const filename = path.split("/").pop()?.toLowerCase() || "";
        const nameWithoutExt = filename.replace(/\.(nro|ovl)$/, "");
        map[nameWithoutExt] = meta.icon_path;

        const cleanTitle = meta.title.toLowerCase().replace(/\s+/g, "-");
        map[cleanTitle] = meta.icon_path;
      }
    });
    return map;
  }, [homebrew]);

  return (
    <section className="view fade-in">
      <PageHeader
        title="Updates"
        subtitle="A denser setup queue for clean installs, core-first refreshes, and ongoing package maintenance."
        actions={
          <div className="button-row compact-row">
            <button
              className={installPlanUpdates?.total_count ? "btn-secondary" : "btn-primary"}
              disabled={!installPlanAll?.total_count || isUpdating}
              onClick={() => runPlannedUpdate("all")}
            >
              <Download size={16} />
              Install all
            </button>
            <button
              className="btn-primary"
              disabled={!installPlanUpdates?.total_count || isUpdating}
              onClick={() => runPlannedUpdate("updates")}
            >
              <Download size={16} />
              Install updates
            </button>
            <button className="btn-secondary" onClick={fetchUpdates} disabled={isSearching}>
              <RefreshCcw size={16} className={isSearching ? "spin" : ""} />
              Refresh
            </button>
          </div>
        }
      />

      <div className="updates-shell">
        <ProgressPanel progress={progress} isUpdating={isUpdating} isSearching={isSearching} />
        <div className="updates-toolbar">
          <div className="search-box">
            <Search size={16} />
            <input
              value={updateQuery}
              onChange={(e) => setUpdateQuery(e.target.value)}
              placeholder="Search packages, ids, or phases"
            />
          </div>
          <div className="updates-toolbar-meta">
            <span>{filteredUpdatesCount} visible</span>
            <span>Install order: Atmosphere → Hekate → everything else</span>
          </div>
        </div>

        <div className="updates-plan-card compact-plan-panel">
          <div className="panel-header">
            <div>
              <h3>Batch install preview</h3>
              <small>Phased sequencing: Core CFW (Atmosphere) → Bootloaders (Hekate) → Standard Packages.</small>
            </div>
          </div>
          <div className="phase-plan">
            {(installPlanAll?.phase_summary || []).map((phase) => (
              <div key={phase.phase} className="phase-chip">
                <span>{phase.label}</span>
                <strong>{phase.count}</strong>
              </div>
            ))}
          </div>
          <div className="plan-preview-timeline-container">
            <div className="plan-preview-timeline">
              {(installPlanAll?.entries || []).map((entry, index) => {
                const isProcessing = isUpdating && progress?.source_id === entry.id;
                const isDone = entry.installed;
                const isNext = !isDone && !isProcessing && (index === 0 || (installPlanAll?.entries || [])[index - 1].installed);

                let nodeStatus = "pending";
                if (isProcessing) nodeStatus = "processing";
                else if (isDone) nodeStatus = "done";
                else if (isNext) nodeStatus = "next";

                return (
                  <div key={entry.id} className={`timeline-node ${nodeStatus}`}>
                    <div className="node-badge">
                      {isDone ? "✓" : index + 1}
                    </div>
                    <div className="node-content">
                      <strong className="node-title">{entry.name}</strong>
                      <span className="node-subtitle">{entry.phase_label}</span>
                      <small className="node-status">
                        {isProcessing ? "Installing..." : isDone ? "Installed" : "Queued"}
                      </small>
                    </div>
                    {index < (installPlanAll?.entries.length || 0) - 1 && (
                      <div className={`node-connector ${isDone ? "done" : ""}`} />
                    )}
                  </div>
                );
              })}
              {!installPlanAll?.entries.length && <p className="empty-inline">Nothing queued right now.</p>}
            </div>
          </div>
        </div>

        {!hasAnyQueue && (
          <EmptyStateCard
            title="Nothing queued yet"
            description="If this is a fresh workspace, add or restore sources first. Otherwise run a scan to refresh install status."
            actions={
              <div className="button-row compact-row">
                <button className="btn-primary" onClick={fetchUpdates} disabled={isSearching}>
                  Run scan
                </button>
                <button className="btn-secondary" onClick={openSources}>
                  Open sources
                </button>
              </div>
            }
          />
        )}

        {groupedUpdates.map((section) => (
          <section key={section.key} className="update-section">
            <div className="update-section-header">
              <div>
                <h3>{section.title}</h3>
                <small>{section.subtitle}</small>
              </div>
              <span className="count-badge">{section.items.length}</span>
            </div>
            <div className="update-section-grid">
              {section.items.map((item) => {
                const isProcessing = isUpdating && progress?.source_id === item.id;
                const isQueuedItem = isUpdating && !item.installed && !isProcessing;

                let displayStatus = item.status.replace(/_/g, " ");
                let statusClass = item.status;

                if (isProcessing) {
                  displayStatus = "Installing...";
                  statusClass = "installing";
                } else if (isQueuedItem) {
                  displayStatus = "Queued";
                  statusClass = "queued";
                }

                return (
                  <article key={item.id} className={`update-card ${isProcessing ? "processing" : ""} ${isQueuedItem ? "queued" : ""}`}>
                    <div className="update-card-top" style={{ display: "flex", gap: "12px", alignItems: "center" }}>
                      <div className="homebrew-icon-container" style={{ width: "36px", height: "36px", display: "flex", alignItems: "center", justifyContent: "center", borderRadius: "var(--radius)", background: "var(--sunken)", flexShrink: 0 }}>
                        <UpdateIcon iconPath={matchedIcon[item.id]} id={item.id} category={item.phase_label} />
                      </div>
                      <div className="card-title-stack" style={{ flexGrow: 1, minWidth: 0 }}>
                        <strong style={{ display: "block", overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>{item.name}</strong>
                        <small>{item.id}</small>
                      </div>
                      <div className="update-card-badges" style={{ flexShrink: 0 }}>
                        {item.phase_label && <span className="phase-badge">{item.phase_label}</span>}
                        <span className={`status-pill ${statusClass}`}>{displayStatus}</span>
                      </div>
                    </div>
                    <div className="update-card-details">
                      <div>
                        <span className="field-label">Version</span>
                        <p>
                          {item.installed
                            ? `${item.local_version || "?"} → ${item.remote_version || "?"}`
                            : `Latest: ${item.remote_version || "unknown"}`}
                        </p>
                      </div>
                      <div>
                        <span className="field-label">Order</span>
                        <p>#{item.install_priority ?? 1000}</p>
                      </div>
                    </div>

                    {isProcessing && progress?.message && (
                      <div className="card-progress-overlay">
                        <div className="spinner compact" />
                        <span className="progress-text">{progress.message}</span>
                      </div>
                    )}

                    <div className="update-card-actions">
                      <button className="btn-secondary" disabled={isUpdating} onClick={() => runUpdate([item.id])}>
                        {isProcessing ? "Installing..." : item.installed ? (item.has_update ? "Update" : "Reinstall") : "Install"}
                      </button>
                    </div>
                  </article>
                );
              })}
            </div>
          </section>
        ))}

        {!groupedUpdates.length && updateQuery.trim() && (
          <EmptyStateCard
            title="No packages match this filter"
            description="Try a shorter search term, clear the filter, or refresh the scan if source data may have changed."
          />
        )}
      </div>
    </section>
  );
}
