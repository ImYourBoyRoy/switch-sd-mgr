// ./src/views/AppsView.tsx
/** Homebrew application inventory and safe uninstall view. */
import { useState, useEffect } from "react";
import { invoke } from "@tauri-apps/api/core";
import { RefreshCcw, Search, Trash2, CheckSquare, Square, AlertCircle, Gamepad2, Layers } from "lucide-react";
import { EmptyStateCard, PageHeader } from "../components/ui";
import type { HomebrewMeta } from "../app-types";

interface AppsViewProps {
  homebrew: Record<string, HomebrewMeta>;
  rescan: () => void;
  openSettings: () => void;
  openUpdates: () => void;
}

function HomebrewIcon({ iconPath }: { iconPath: string | null }) {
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
          // Convert bytes to base64 Data URL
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
    return <img src={src} alt="App Icon" className="homebrew-icon-img" />;
  }

  return <Gamepad2 size={22} className="muted-color" style={{ opacity: 0.7 }} />;
}

export function AppsView({ homebrew, rescan, openSettings, openUpdates }: AppsViewProps) {
  const [searchQuery, setSearchQuery] = useState("");
  const [selectedPaths, setSelectedPaths] = useState<string[]>([]);
  const [confirmUninstallPath, setConfirmUninstallPath] = useState<string | null>(null);
  const [confirmBulk, setConfirmBulk] = useState(false);
  const [isDeleting, setIsDeleting] = useState(false);
  const [actionMessage, setActionMessage] = useState<string | null>(null);

  const entries = Object.entries(homebrew);

  // Filter homebrew based on search query
  const filteredEntries = entries.filter(([_path, meta]) => {
    const term = searchQuery.toLowerCase();
    return (
      meta.title.toLowerCase().includes(term) ||
      (meta.author || "").toLowerCase().includes(term) ||
      (meta.version || "").toLowerCase().includes(term) ||
      _path.toLowerCase().includes(term)
    );
  });

  const handleSelectAll = () => {
    if (selectedPaths.length === filteredEntries.length) {
      setSelectedPaths([]);
    } else {
      setSelectedPaths(filteredEntries.map(([path]) => path));
    }
  };

  const handleToggleSelect = (path: string) => {
    setSelectedPaths((prev) =>
      prev.includes(path) ? prev.filter((p) => p !== path) : [...prev, path]
    );
  };

  const handleSingleDelete = async (path: string) => {
    setIsDeleting(true);
    setActionMessage(null);
    try {
      await invoke("cmd_uninstall_homebrew", { path });
      setConfirmUninstallPath(null);
      setSelectedPaths((prev) => prev.filter((p) => p !== path));
      rescan();
      setActionMessage("Package uninstalled successfully.");
      setTimeout(() => setActionMessage(null), 3000);
    } catch (e) {
      setActionMessage(`Error: ${e}`);
    } finally {
      setIsDeleting(false);
    }
  };

  const handleBulkDelete = async () => {
    setIsDeleting(true);
    setActionMessage(null);
    try {
      const result = await invoke<string>("cmd_uninstall_homebrew_bulk", { paths: selectedPaths });
      setConfirmBulk(false);
      setSelectedPaths([]);
      rescan();
      setActionMessage(result);
      setTimeout(() => setActionMessage(null), 3000);
    } catch (e) {
      setActionMessage(`Error: ${e}`);
    } finally {
      setIsDeleting(false);
    }
  };

  return (
    <section className="view fade-in">
      <PageHeader
        title="Detected homebrew"
        subtitle="Dynamically scan and manage physical NRO packages and overlay binaries on your Switch SD target."
        actions={
          <div className="button-row compact-row">
            <button className="btn-secondary" onClick={rescan}>
              <RefreshCcw size={16} />
              Rescan
            </button>
          </div>
        }
      />

      {entries.length ? (
        <div className="homebrew-manager-shell">
          {/* Stats Bar */}
          <div className="homebrew-stats-bar elevated-card">
            <div className="stat-item">
              <Layers size={18} className="theme-color" />
              <div>
                <strong>{entries.length} Apps Scanned</strong>
                <small>Physical homebrews & overlays</small>
              </div>
            </div>
            <div className="stat-item">
              <CheckSquare size={18} className="theme-color" />
              <div>
                <strong>{selectedPaths.length} Selected</strong>
                <small>Ready for action</small>
              </div>
            </div>
          </div>

          <div className="toolbar elevated-card">
            <div className="search-box">
              <Search size={16} />
              <input
                value={searchQuery}
                onChange={(e) => setSearchQuery(e.target.value)}
                placeholder="Search installed homebrew..."
              />
            </div>
            <div className="button-row compact-row">
              <button
                className="btn-secondary"
                onClick={handleSelectAll}
                disabled={!filteredEntries.length}
              >
                {selectedPaths.length === filteredEntries.length && filteredEntries.length > 0
                  ? "Deselect All"
                  : "Select All"}
              </button>
              <button
                className="btn-danger"
                disabled={!selectedPaths.length}
                onClick={() => setConfirmBulk(true)}
              >
                <Trash2 size={16} />
                Uninstall Selected ({selectedPaths.length})
              </button>
            </div>
          </div>

          {actionMessage && (
            <div className={`action-banner ${actionMessage.startsWith("Error") ? "error" : "success"} elevated-card fade-in`}>
              <span>{actionMessage}</span>
            </div>
          )}

          {/* Confirm Single Delete Modal */}
          {confirmUninstallPath && (
            <div className="modal-overlay fade-in">
              <div className="modal-card elevated-card warning-card">
                <div className="modal-header">
                  <AlertCircle size={24} className="error-color" />
                  <h3>Confirm Uninstall</h3>
                </div>
                <div className="modal-body">
                  <p>Are you sure you want to delete the homebrew package at the following path?</p>
                  <code className="path-code">{confirmUninstallPath}</code>
                  <p className="note-text">Warning: This action is permanent and cannot be undone.</p>
                </div>
                <div className="modal-footer">
                  <button className="btn-secondary" onClick={() => setConfirmUninstallPath(null)} disabled={isDeleting}>
                    Cancel
                  </button>
                  <button className="btn-danger" onClick={() => handleSingleDelete(confirmUninstallPath)} disabled={isDeleting}>
                    {isDeleting ? "Uninstalling..." : "Confirm Delete"}
                  </button>
                </div>
              </div>
            </div>
          )}

          {/* Confirm Bulk Delete Modal */}
          {confirmBulk && (
            <div className="modal-overlay fade-in">
              <div className="modal-card elevated-card warning-card">
                <div className="modal-header">
                  <AlertCircle size={24} className="error-color" />
                  <h3>Bulk Uninstall</h3>
                </div>
                <div className="modal-body">
                  <p>Are you sure you want to delete the <strong>{selectedPaths.length}</strong> selected homebrew package(s) from the SD card?</p>
                  <p className="note-text">Warning: This will permanently delete the files from the working directory.</p>
                </div>
                <div className="modal-footer">
                  <button className="btn-secondary" onClick={() => setConfirmBulk(false)} disabled={isDeleting}>
                    Cancel
                  </button>
                  <button className="btn-danger" onClick={handleBulkDelete} disabled={isDeleting}>
                    {isDeleting ? "Uninstalling..." : "Confirm Delete"}
                  </button>
                </div>
              </div>
            </div>
          )}

          {filteredEntries.length ? (
            <div className="card-grid homebrew-grid">
              {filteredEntries.map(([path, meta]) => {
                const isSelected = selectedPaths.includes(path);
                return (
                  <article
                    key={path}
                    className={`homebrew-card elevated-card clickable ${isSelected ? "selected" : ""}`}
                    onClick={() => handleToggleSelect(path)}
                    onKeyDown={(event) => {
                      if (event.key === "Enter" || event.key === " ") {
                        event.preventDefault();
                        handleToggleSelect(path);
                      }
                    }}
                    role="checkbox"
                    aria-checked={isSelected}
                    tabIndex={0}
                  >
                    <div className="homebrew-card-header">
                      <div className="select-indicator">
                        {isSelected ? (
                          <CheckSquare size={18} className="theme-color" />
                        ) : (
                          <Square size={18} className="muted-color" />
                        )}
                      </div>
                      <div className="homebrew-icon-container">
                        <HomebrewIcon iconPath={meta.icon_path} />
                      </div>
                      <div className="card-title-stack">
                        <strong>{meta.title}</strong>
                        <small>{meta.author || "Unknown Author"}</small>
                      </div>
                      <span className="version-tag">v{meta.version || "1.0.0"}</span>
                    </div>
                    <div className="homebrew-card-body">
                      <div className="path-display">
                        <span className="field-label">Location</span>
                        <p>{path}</p>
                      </div>
                    </div>
                    <div className="homebrew-card-actions">
                      <button
                        className="btn-danger compact-btn"
                        onClick={(event) => {
                          event.stopPropagation();
                          setConfirmUninstallPath(path);
                        }}
                      >
                        Uninstall
                      </button>
                    </div>
                  </article>
                );
              })}
            </div>
          ) : (
            <EmptyStateCard
              title="No matching homebrew"
              description="Try adjusting your search query to find the installed homebrew package."
            />
          )}
        </div>
      ) : (
        <EmptyStateCard
          title="No homebrew detected yet"
          description="The active SD target target directory does not contain any /switch/*.nro or subfolder homebrew files. Scan again or run installs to populate your card."
          actions={
            <div className="button-row compact-row">
              <button className="btn-primary" onClick={openUpdates}>
                Open updates
              </button>
              <button className="btn-secondary" onClick={openSettings}>
                Review settings
              </button>
            </div>
          }
        />
      )}
    </section>
  );
}
