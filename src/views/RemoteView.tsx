// ./src/views/RemoteView.tsx
// ./src/views/RemoteView.tsx
/** SSH/SFTP workspace browser, config editor, and remote install controls. */
import { useState, useEffect, useCallback } from "react";
import type { Dispatch, SetStateAction } from "react";
import { invoke } from "@tauri-apps/api/core";
import { PageHeader, PathValue } from "../components/ui";
import { InlineLoader } from "../components/kit";
import {
  Upload,
  Wifi,
  Folder,
  File,
  ArrowUp,
  RefreshCw,
  Trash2,
  Download,
  FolderPlus,
  FileCode,
} from "lucide-react";
import type { InstallPlanResponse } from "../app-types";

interface RemoteViewProps {
  sshHost: string;
  setSshHost: Dispatch<SetStateAction<string>>;
  sshUser: string;
  setSshUser: Dispatch<SetStateAction<string>>;
  sshPass: string;
  setSshPass: Dispatch<SetStateAction<string>>;
  trustNewHost: boolean;
  setTrustNewHost: Dispatch<SetStateAction<boolean>>;
  allowUnrestrictedRemotePaths: boolean;
  setAllowUnrestrictedRemotePaths: Dispatch<SetStateAction<boolean>>;
  isSshConnected: boolean;
  connectSsh: () => void;
  remoteRoot: string;
  setRemoteRoot: Dispatch<SetStateAction<string>>;
  installPlanAll: InstallPlanResponse | null;
  installPlanUpdates: InstallPlanResponse | null;
  isUpdating: boolean;
  runRemoteUpdate: (ids: string[]) => void;
  remotePath: string;
  setRemotePath: Dispatch<SetStateAction<string>>;
  readRemote: () => void;
  writeRemote: () => void;
  remoteConfig: string;
  setRemoteConfig: Dispatch<SetStateAction<string>>;
  sdRoot: string;
}

interface FileEntry {
  name: string;
  path: string;
  is_dir: boolean;
  size: number;
}

export function RemoteView({
  sshHost,
  setSshHost,
  sshUser,
  setSshUser,
  sshPass,
  setSshPass,
  trustNewHost,
  setTrustNewHost,
  allowUnrestrictedRemotePaths,
  setAllowUnrestrictedRemotePaths,
  isSshConnected,
  connectSsh,
  remoteRoot,
  setRemoteRoot,
  installPlanAll,
  installPlanUpdates,
  isUpdating,
  runRemoteUpdate,
  remotePath,
  setRemotePath,
  readRemote,
  writeRemote,
  remoteConfig,
  setRemoteConfig,
  sdRoot,
}: RemoteViewProps) {
  const totalTransferable = installPlanAll?.total_count || 0;

  // Remote SFTP States
  const [currentRemotePath, setCurrentRemotePath] = useState(remoteRoot || "/");
  const [remoteFiles, setRemoteFiles] = useState<FileEntry[]>([]);
  const [remoteLoading, setRemoteLoading] = useState(false);
  const [remoteError, setRemoteError] = useState<string | null>(null);

  // Local Filesystem States
  const [currentLocalPath, setCurrentLocalPath] = useState(sdRoot || "./sd");
  const [localFiles, setLocalFiles] = useState<FileEntry[]>([]);
  const [localLoading, setLocalLoading] = useState(false);
  const [localError, setLocalError] = useState<string | null>(null);

  // Load Remote files over SFTP
  const loadRemoteFiles = useCallback(async (path: string) => {
    if (!isSshConnected) return;
    setRemoteLoading(true);
    setRemoteError(null);
    try {
      const normalizedPath = path.replace(/\\/g, "/");
      const files: FileEntry[] = await invoke("ssh_list_dir", { path: normalizedPath });
      setRemoteFiles(files);
      setCurrentRemotePath(normalizedPath);
    } catch (err: unknown) {
      setRemoteError(String(err));
    } finally {
      setRemoteLoading(false);
    }
  }, [isSshConnected]);

  // Load Local files
  const loadLocalFiles = useCallback(async (path: string) => {
    setLocalLoading(true);
    setLocalError(null);
    try {
      const files: FileEntry[] = await invoke("cmd_list_local_dir", { path });
      setLocalFiles(files);
      setCurrentLocalPath(path);
    } catch (err: unknown) {
      setLocalError(String(err));
    } finally {
      setLocalLoading(false);
    }
  }, []);

  useEffect(() => {
    if (isSshConnected) {
      void loadRemoteFiles(remoteRoot || "/");
    } else {
      setRemoteFiles([]);
    }
  }, [isSshConnected, loadRemoteFiles, remoteRoot]);

  useEffect(() => {
    if (sdRoot) {
      loadLocalFiles(sdRoot);
    }
  }, [loadLocalFiles, sdRoot]);

  // Helper to compute parent directory paths
  const navigateUp = (path: string, isRemote: boolean) => {
    const parts = path.split(/[/\\]/).filter(Boolean);
    if (parts.length === 0) return;
    parts.pop();
    if (isRemote) {
      const nextPath = "/" + parts.join("/");
      loadRemoteFiles(nextPath);
    } else {
      const separator = path.includes("\\") || /^[A-Za-z]:/.test(path) ? "\\" : "/";
      const nextPath =
        parts.length === 1 && /^[A-Za-z]:$/.test(parts[0])
          ? `${parts[0]}${separator}`
          : parts.join(separator);
      // Prevent going above drive roots on Windows
      if (nextPath.length >= 2) {
        loadLocalFiles(nextPath);
      }
    }
  };

  // SFTP Operations
  const handleUpload = async (localFile: FileEntry) => {
    if (!isSshConnected) return;
    const destRemote = currentRemotePath === "/" ? `/${localFile.name}` : `${currentRemotePath}/${localFile.name}`;
    setRemoteLoading(true);
    try {
      await invoke("ssh_upload_file", { localPath: localFile.path, remotePath: destRemote });
      await loadRemoteFiles(currentRemotePath);
    } catch (err: unknown) {
      setRemoteError(`Upload failed: ${String(err)}`);
    } finally {
      setRemoteLoading(false);
    }
  };

  const handleDownload = async (remoteFile: FileEntry) => {
    const separator = currentLocalPath.includes("\\") || /^[A-Za-z]:/.test(currentLocalPath) ? "\\" : "/";
    const destLocal = `${currentLocalPath.replace(/[\\/]+$/, "")}${separator}${remoteFile.name}`;
    setLocalLoading(true);
    try {
      await invoke("ssh_download_file", { remotePath: remoteFile.path, localPath: destLocal });
      await loadLocalFiles(currentLocalPath);
    } catch (err: unknown) {
      setLocalError(`Download failed: ${String(err)}`);
    } finally {
      setLocalLoading(false);
    }
  };

  const handleDeleteRemote = async (path: string) => {
    if (!confirm("Are you sure you want to delete this remote item?")) return;
    setRemoteLoading(true);
    try {
      await invoke("ssh_delete_item", { path });
      await loadRemoteFiles(currentRemotePath);
    } catch (err: unknown) {
      setRemoteError(`Delete failed: ${String(err)}`);
    } finally {
      setRemoteLoading(false);
    }
  };

  const handleDeleteLocal = async (path: string) => {
    if (!confirm("Are you sure you want to delete this local item?")) return;
    setLocalLoading(true);
    try {
      await invoke("cmd_local_delete_item", { path });
      await loadLocalFiles(currentLocalPath);
    } catch (err: unknown) {
      setLocalError(`Delete failed: ${String(err)}`);
    } finally {
      setLocalLoading(false);
    }
  };

  const handleCreateRemoteFolder = async () => {
    const name = prompt("Enter new folder name:");
    if (!name) return;
    const target = currentRemotePath === "/" ? `/${name}` : `${currentRemotePath}/${name}`;
    setRemoteLoading(true);
    try {
      await invoke("ssh_create_directory", { path: target });
      await loadRemoteFiles(currentRemotePath);
    } catch (err: unknown) {
      setRemoteError(`Create directory failed: ${String(err)}`);
    } finally {
      setRemoteLoading(false);
    }
  };

  const handleCreateLocalFolder = async () => {
    const name = prompt("Enter new folder name:");
    if (!name) return;
    const target = `${currentLocalPath.replace(/[\\/]+$/, "")}\\${name}`;
    setLocalLoading(true);
    try {
      await invoke("cmd_local_create_directory", { path: target });
      await loadLocalFiles(currentLocalPath);
    } catch (err: unknown) {
      setLocalError(`Create directory failed: ${String(err)}`);
    } finally {
      setLocalLoading(false);
    }
  };

  // Helper: Open file in Config Editor panel
  const handleEditRemoteFile = (file: FileEntry) => {
    setRemotePath(file.path);
    readRemote();
  };

  const formatSize = (bytes: number) => {
    if (bytes === 0) return "0 B";
    const k = 1024;
    const sizes = ["B", "KB", "MB", "GB"];
    const i = Math.floor(Math.log(bytes) / Math.log(k));
    return parseFloat((bytes / Math.pow(k, i)).toFixed(2)) + " " + sizes[i];
  };

  const isConfigOrText = (name: string) => {
    const lower = name.toLowerCase();
    return lower.endsWith(".ini") || lower.endsWith(".txt") || lower.endsWith(".json") || lower.endsWith(".cfg");
  };

  return (
    <section className="view fade-in">
      <PageHeader
        title="SSH Remote Management"
        subtitle="Connect directly to the Switch, push install queues over SSH, and manage remote config files without pulling the SD card out."
      />

      <div className="panel-grid remote-grid">
        {/* Connection Setup Pane */}
        <div className="panel">
          <div className="panel-header">
            <div>
              <h3>SSH Server Connection</h3>
              <small>Enter Switch IP, port (default SFTP), user credentials, and connect.</small>
            </div>
          </div>
          <div className="field-grid">
            <div className="field-stack">
              <span className="form-label">Host / IP address</span>
              <input placeholder="192.168.1.xxx" value={sshHost} onChange={(e) => setSshHost(e.target.value)} />
            </div>
            <div className="field-stack">
              <span className="form-label">SSH User</span>
              <input placeholder="root" value={sshUser} onChange={(e) => setSshUser(e.target.value)} />
            </div>
            <div className="field-stack">
              <span className="form-label">SSH Password</span>
              <input
                placeholder="password"
                type="password"
                value={sshPass}
                onChange={(e) => setSshPass(e.target.value)}
              />
            </div>
          </div>
          <div className="button-row compact-row mt-2">
            <button className="btn-primary" onClick={connectSsh}>
              <Wifi size={16} />
              {isSshConnected ? "Reconnect Link" : "Establish SSH Link"}
            </button>
            <span className={`status-pill ${isSshConnected ? "up_to_date" : "not_installed"}`}>
              {isSshConnected ? "Connected" : "Not connected"}
            </span>
          </div>
          <label className="checkbox-row mt-2">
            <input
              type="checkbox"
              checked={trustNewHost}
              onChange={(event) => setTrustNewHost(event.target.checked)}
            />
            Trust new host key (verify the fingerprint in the error before enabling)
          </label>

          <div className="field-stack mt-2">
            <span className="form-label">Remote SD Mount Root</span>
            <input placeholder="/" value={remoteRoot} onChange={(e) => setRemoteRoot(e.target.value)} />
          </div>
          <label className="checkbox-row mt-2">
            <input
              type="checkbox"
              checked={allowUnrestrictedRemotePaths}
              onChange={(event) => setAllowUnrestrictedRemotePaths(event.target.checked)}
            />
            Allow unrestricted remote paths (advanced; required only when the SSH server exposes the SD root as /)
          </label>

          {totalTransferable > 0 ? (
            <div className="mt-2">
              <div className="button-row compact-row">
                <button
                  className="btn-secondary"
                  disabled={!isSshConnected || !installPlanAll?.total_count || isUpdating}
                  onClick={() => runRemoteUpdate((installPlanAll?.entries || []).map((entry) => entry.id))}
                >
                  <Upload size={16} />
                  Deploy installation queue ({installPlanAll?.total_count} files)
                </button>
                <button
                  className="btn-secondary"
                  disabled={!isSshConnected || !installPlanUpdates?.total_count || isUpdating}
                  onClick={() => runRemoteUpdate((installPlanUpdates?.entries || []).map((entry) => entry.id))}
                >
                  <Upload size={16} />
                  Deploy updates only ({installPlanUpdates?.total_count} files)
                </button>
              </div>
            </div>
          ) : (
            <div className="mt-2">
              <small className="inline-helper">Run a local scan first to generate a smart installation plan.</small>
            </div>
          )}
        </div>

        {/* Remote Config Editor Panel */}
        <div className="panel">
          <div className="panel-header">
            <div>
              <h3>Remote Config Quick-Editor</h3>
              <small>Read and write files directly inside the Switch filesystem.</small>
            </div>
          </div>
          <div className="field-stack">
            <span className="form-label">Active file path</span>
            <input value={remotePath} onChange={(e) => setRemotePath(e.target.value)} />
          </div>
          <div className="button-row compact-row">
            <button className="btn-secondary" disabled={!isSshConnected} onClick={readRemote}>
              Read File
            </button>
            <button className="btn-secondary" disabled={!isSshConnected} onClick={writeRemote}>
              Save Overwrite
            </button>
          </div>
          <textarea
            className="editor-area mt-2"
            value={remoteConfig}
            onChange={(e) => setRemoteConfig(e.target.value)}
            placeholder="Remote file content will load here. Double-click text files in the file explorer below to edit them here."
          />
        </div>
      </div>

      {/* Dual Explorer Workspace (Visible when connected) */}
      <div className="explorer-layout mt-4">
        <div className="explorer-grid">

          {/* Local Directory Explorer Pane */}
          <div className="explorer-pane">
            <div className="explorer-header pb-2">
              <div>
                <strong>Local PC Workspace</strong>
                <PathValue path={currentLocalPath} />
              </div>
              <div className="button-row compact-row">
                <button
                  className="btn-ghost btn-icon"
                  onClick={() => navigateUp(currentLocalPath, false)}
                  title="Up one folder"
                >
                  <ArrowUp size={16} />
                </button>
                <button
                  className="btn-ghost btn-icon"
                  onClick={handleCreateLocalFolder}
                  title="Create folder"
                >
                  <FolderPlus size={16} />
                </button>
                <button
                  className="btn-ghost btn-icon"
                  onClick={() => loadLocalFiles(currentLocalPath)}
                  title="Refresh listing"
                >
                  <RefreshCw size={16} />
                </button>
              </div>
            </div>

            {localError && <div className="error-copy my-2">{localError}</div>}

            <div className="file-list-container">
              {localLoading ? (
                <div className="loading-copy py-4"><InlineLoader label="Scanning local files..." /></div>
              ) : localFiles.length === 0 ? (
                <div className="loading-copy py-4 text-muted">Folder is empty.</div>
              ) : (
                <table className="explorer-table">
                  <thead>
                    <tr>
                      <th>Name</th>
                      <th>Size</th>
                      <th style={{ textAlign: "right" }}>Actions</th>
                    </tr>
                  </thead>
                  <tbody>
                    {localFiles.map((file) => (
                      <tr
                        key={file.path}
                        className={file.is_dir ? "row-dir" : "row-file"}
                        onDoubleClick={() => file.is_dir && loadLocalFiles(file.path)}
                      >
                        <td>
                          <span className="file-icon-cell">
                            {file.is_dir ? (
                              <Folder size={16} className="color-folder" />
                            ) : isConfigOrText(file.name) ? (
                              <FileCode size={16} className="color-config" />
                            ) : (
                              <File size={16} className="color-file" />
                            )}
                            <span className="file-name-text">{file.name}</span>
                          </span>
                        </td>
                        <td>{file.is_dir ? "--" : formatSize(file.size)}</td>
                        <td style={{ textAlign: "right" }}>
                          <div className="row-actions">
                            {isSshConnected && !file.is_dir && (
                              <button
                                className="btn-ghost btn-icon-small"
                                onClick={() => handleUpload(file)}
                                title="Upload to Switch"
                              >
                                <Upload size={14} />
                              </button>
                            )}
                            <button
                              className="btn-ghost btn-icon-small text-danger"
                              onClick={() => handleDeleteLocal(file.path)}
                              title="Delete local"
                            >
                              <Trash2 size={14} />
                            </button>
                          </div>
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              )}
            </div>
          </div>

          {/* Remote Directory Explorer Pane */}
          <div className="explorer-pane">
            <div className="explorer-header pb-2">
              <div>
                <strong>Remote Switch SD (SFTP)</strong>
                {isSshConnected ? (
                  <PathValue path={currentRemotePath} />
                ) : (
                  <span className="text-muted text-small">Disconnect link active</span>
                )}
              </div>
              <div className="button-row compact-row">
                <button
                  className="btn-ghost btn-icon"
                  disabled={!isSshConnected}
                  onClick={() => navigateUp(currentRemotePath, true)}
                  title="Up one folder"
                >
                  <ArrowUp size={16} />
                </button>
                <button
                  className="btn-ghost btn-icon"
                  disabled={!isSshConnected}
                  onClick={handleCreateRemoteFolder}
                  title="Create folder"
                >
                  <FolderPlus size={16} />
                </button>
                <button
                  className="btn-ghost btn-icon"
                  disabled={!isSshConnected}
                  onClick={() => loadRemoteFiles(currentRemotePath)}
                  title="Refresh listing"
                >
                  <RefreshCw size={16} />
                </button>
              </div>
            </div>

            {!isSshConnected ? (
              <div className="empty-explorer-message">
                <p>Connect over SSH at the top to access the Switch filesystem.</p>
              </div>
            ) : remoteError ? (
              <div className="error-copy my-2">{remoteError}</div>
            ) : (
              <div className="file-list-container">
                {remoteLoading ? (
                  <div className="loading-copy py-4"><InlineLoader label="Scanning Switch files over WiFi..." /></div>
                ) : remoteFiles.length === 0 ? (
                  <div className="loading-copy py-4 text-muted">Folder is empty.</div>
                ) : (
                  <table className="explorer-table">
                    <thead>
                      <tr>
                        <th>Name</th>
                        <th>Size</th>
                        <th style={{ textAlign: "right" }}>Actions</th>
                      </tr>
                    </thead>
                    <tbody>
                      {remoteFiles.map((file) => (
                        <tr
                          key={file.path}
                          className={file.is_dir ? "row-dir" : "row-file"}
                          onDoubleClick={() => {
                            if (file.is_dir) {
                              loadRemoteFiles(file.path);
                            } else if (isConfigOrText(file.name)) {
                              handleEditRemoteFile(file);
                            }
                          }}
                        >
                          <td>
                            <span className="file-icon-cell">
                              {file.is_dir ? (
                                <Folder size={16} className="color-folder" />
                              ) : isConfigOrText(file.name) ? (
                                <FileCode size={16} className="color-config" />
                              ) : (
                                <File size={16} className="color-file" />
                              )}
                              <span className="file-name-text">{file.name}</span>
                            </span>
                          </td>
                          <td>{file.is_dir ? "--" : formatSize(file.size)}</td>
                          <td style={{ textAlign: "right" }}>
                            <div className="row-actions">
                              {!file.is_dir && (
                                <>
                                  {isConfigOrText(file.name) && (
                                    <button
                                      className="btn-ghost btn-icon-small"
                                      onClick={() => handleEditRemoteFile(file)}
                                      title="Open in editor"
                                    >
                                      <FileCode size={14} />
                                    </button>
                                  )}
                                  <button
                                    className="btn-ghost btn-icon-small"
                                    onClick={() => handleDownload(file)}
                                    title="Download to PC"
                                  >
                                    <Download size={14} />
                                  </button>
                                </>
                              )}
                              <button
                                className="btn-ghost btn-icon-small text-danger"
                                onClick={() => handleDeleteRemote(file.path)}
                                title="Delete remote"
                              >
                                <Trash2 size={14} />
                              </button>
                            </div>
                          </td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                )}
              </div>
            )}
          </div>

        </div>
      </div>
    </section>
  );
}
