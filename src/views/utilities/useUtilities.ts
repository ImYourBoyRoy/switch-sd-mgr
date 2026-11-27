// ./src/views/utilities/useUtilities.ts
/**
 * Owns CFW utility state and Tauri side effects for the utilities surface.
 * The hook keeps filesystem/network work out of presentational panels and returns
 * stable actions/state for dashboard navigation and each focused utility panel.
 */

import { useCallback, useEffect, useRef, useState, type ChangeEvent, type DragEvent } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { ask, open, save } from "@tauri-apps/plugin-dialog";
import type {
  BenchmarkResult,
  BackupPreview,
  BiosStatus,
  DnsStatus,
  ProgressEventPayload,
  PreflightReport,
  SubTab,
  SysmoduleStatus,
  UtilityMessage,
} from "./types";

export function useUtilities() {
  const [activeSubTab, setActiveSubTab] = useState<SubTab | null>(null);
  const [message, setMessage] = useState<UtilityMessage | null>(null);

  const [imageLoaded, setImageLoaded] = useState(false);
  const [isInjectingLogo, setIsInjectingLogo] = useState(false);
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const fileInputRef = useRef<HTMLInputElement | null>(null);

  const [securityLoading, setSecurityLoading] = useState(false);
  const [dnsStatus, setDnsStatus] = useState<DnsStatus | null>(null);
  const [benchLoading, setBenchLoading] = useState(false);
  const [benchResult, setBenchResult] = useState<BenchmarkResult | null>(null);
  const [biosLoading, setBiosLoading] = useState(false);
  const [biosList, setBiosList] = useState<BiosStatus[]>([]);
  const [sysmodulesList, setSysmodulesList] = useState<SysmoduleStatus[]>([]);
  const [sysmodulesLoading, setSysmodulesLoading] = useState(false);
  const [backupLoading, setBackupLoading] = useState(false);
  const [backupProgress, setBackupProgress] = useState<number | null>(null);
  const [preflightLoading, setPreflightLoading] = useState(false);
  const [preflightReport, setPreflightReport] = useState<PreflightReport | null>(null);

  const notify = useCallback((text: string, type: UtilityMessage["type"] = "info") => {
    setMessage({ text, type });
    window.setTimeout(() => setMessage(null), 8000);
  }, []);

  const runSecurityAudit = useCallback(async (silent = false) => {
    if (!silent) setSecurityLoading(true);
    try {
      const result = await invoke<DnsStatus>("cmd_test_telemetry_blocks");
      setDnsStatus(result);
      if (!silent) notify("Security scan completed.", "success");
    } catch (error) {
      if (!silent) notify(`Failed to audit security blocks: ${error}`, "error");
    } finally {
      if (!silent) setSecurityLoading(false);
    }
  }, [notify]);

  const loadSysmodules = useCallback(async (silent = false) => {
    if (!silent) setSysmodulesLoading(true);
    try {
      setSysmodulesList(await invoke<SysmoduleStatus[]>("cmd_list_sysmodules"));
    } catch (error) {
      if (!silent) notify(`Failed to scan sysmodules: ${error}`, "error");
    } finally {
      if (!silent) setSysmodulesLoading(false);
    }
  }, [notify]);

  const handleToggleSysmodule = useCallback(async (titleId: string, currentEnabled: boolean) => {
    try {
      await invoke("cmd_toggle_sysmodule", { titleId, enabled: !currentEnabled });
      setSysmodulesList((previous) => previous.map((item) => (
        item.title_id === titleId ? { ...item, enabled: !currentEnabled } : item
      )));
      const moduleName = sysmodulesList.find((item) => item.title_id === titleId)?.name ?? titleId;
      notify(`${moduleName} auto-boot ${!currentEnabled ? "enabled" : "disabled"} successfully.`, "success");
    } catch (error) {
      notify(`Failed to toggle sysmodule: ${error}`, "error");
    }
  }, [notify, sysmodulesList]);

  const listenForProgress = useCallback(async (setProgress: (progress: number) => void) => (
    listen<ProgressEventPayload>("sd-updater://progress", (event) => {
      if (typeof event.payload.progress === "number") setProgress(event.payload.progress);
    })
  ), []);

  const handleCreateBackup = useCallback(async () => {
    let unlisten: (() => void) | undefined;
    try {
      const selectedPath = await save({
        title: "Save Core SD Backup",
        defaultPath: "switch_sd_core_backup.zip",
        filters: [{ name: "Zip Archive", extensions: ["zip"] }],
      });
      if (!selectedPath) return;
      setBackupLoading(true);
      setBackupProgress(0);
      notify("Creating core SD card backup...", "info");
      unlisten = await listenForProgress((progress) => setBackupProgress(progress));
      await invoke("cmd_backup_sd", { zipPath: selectedPath });
      setBackupProgress(null);
      notify("Core SD backup saved successfully!", "success");
    } catch (error) {
      notify(`Backup failed: ${error}`, "error");
    } finally {
      unlisten?.();
      setBackupLoading(false);
    }
  }, [listenForProgress, notify]);

  const handleRestoreBackup = useCallback(async () => {
    let unlisten: (() => void) | undefined;
    try {
      const selectedPath = await open({
        title: "Select Backup ZIP to Restore",
        multiple: false,
        directory: false,
        filters: [{ name: "Zip Archive", extensions: ["zip"] }],
      });
      if (!selectedPath) return;
      const preview = await invoke<BackupPreview>("cmd_preview_sd_restore", { zipPath: selectedPath });
      const sizeMiB = (preview.uncompressed_bytes / (1024 * 1024)).toFixed(1);
      const confirmed = await ask(
        `Restore preview\n\nEntries: ${preview.file_count}\nUncompressed size: ${sizeMiB} MiB\nRoots: ${preview.roots.join(", ")}\n\nConflict policy: ${preview.conflict_policy}\n\nContinue?`,
        { title: "Confirm SD Restore", kind: "warning" },
      );
      if (!confirmed) return;
      setBackupLoading(true);
      setBackupProgress(0);
      notify("Restoring core SD card from backup...", "info");
      unlisten = await listenForProgress((progress) => setBackupProgress(progress));
      await invoke("cmd_restore_sd", { zipPath: selectedPath });
      setBackupProgress(null);
      notify("SD card workspace restored successfully!", "success");
    } catch (error) {
      notify(`Restore failed: ${error}`, "error");
    } finally {
      unlisten?.();
      setBackupLoading(false);
    }
  }, [listenForProgress, notify]);

  const runStorageBenchmark = useCallback(async () => {
    setBenchLoading(true);
    setBenchResult(null);
    try {
      const result = await invoke<BenchmarkResult>("cmd_benchmark_storage");
      setBenchResult(result);
      if (result.error) notify(`Benchmark finished with error: ${result.error}`, "error");
      else if (!result.integrity_passed) notify("CAUTION: Disk write-read integrity verification FAILED!", "error");
      else notify("SD Card speed test and data validation complete.", "success");
    } catch (error) {
      notify(`Failed to run storage benchmark: ${error}`, "error");
    } finally {
      setBenchLoading(false);
    }
  }, [notify]);

  const runPreflight = useCallback(async () => {
    setPreflightLoading(true);
    try {
      setPreflightReport(await invoke<PreflightReport>("cmd_preflight_scan"));
    } catch (error) {
      notify(`SD preflight failed: ${error}`, "error");
    } finally {
      setPreflightLoading(false);
    }
  }, [notify]);

  const runBiosDoctor = useCallback(async (silent = false) => {
    if (!silent) setBiosLoading(true);
    try {
      setBiosList(await invoke<BiosStatus[]>("cmd_validate_retroarch_bios"));
      if (!silent) notify("BIOS integrity audit completed.", "success");
    } catch (error) {
      if (!silent) notify(`Failed to scan BIOS files: ${error}`, "error");
    } finally {
      if (!silent) setBiosLoading(false);
    }
  }, [notify]);

  useEffect(() => {
    if (activeSubTab === "security" && !dnsStatus) void runSecurityAudit(true);
    else if (activeSubTab === "emulation" && biosList.length === 0) void runBiosDoctor(true);
    else if (activeSubTab === "sysmodules" && sysmodulesList.length === 0) void loadSysmodules(true);
    else if (activeSubTab === "preflight" && !preflightReport) void runPreflight();
  }, [activeSubTab, biosList.length, dnsStatus, loadSysmodules, preflightReport, runBiosDoctor, runPreflight, runSecurityAudit, sysmodulesList.length]);

  const loadLogoImage = useCallback((file: File) => {
    if (!file.type.startsWith("image/")) {
      notify("Please upload a valid image file.", "error");
      return;
    }
    const reader = new FileReader();
    reader.onload = (event) => {
      const image = new Image();
      image.onload = () => {
        const canvas = canvasRef.current;
        const context = canvas?.getContext("2d");
        if (!canvas || !context) return;
        canvas.width = 720;
        canvas.height = 1280;
        context.fillStyle = "#000000";
        context.fillRect(0, 0, 720, 1280);
        const imageRatio = image.width / image.height;
        const targetRatio = 720 / 1280;
        let drawWidth = 720;
        let drawHeight = 1280;
        let offsetX = 0;
        let offsetY = 0;
        if (imageRatio > targetRatio) {
          drawWidth = 1280 * imageRatio;
          offsetX = (720 - drawWidth) / 2;
        } else {
          drawHeight = 720 / imageRatio;
          offsetY = (1280 - drawHeight) / 2;
        }
        context.drawImage(image, offsetX, offsetY, drawWidth, drawHeight);
        setImageLoaded(true);
        notify("Custom image loaded and scaled to exactly 720x1280.", "success");
      };
      image.src = event.target?.result as string;
    };
    reader.readAsDataURL(file);
  }, [notify]);

  const handleLogoFileChange = useCallback((event: ChangeEvent<HTMLInputElement>) => {
    const file = event.target.files?.[0];
    if (file) loadLogoImage(file);
  }, [loadLogoImage]);

  const handleLogoDrop = useCallback((event: DragEvent<HTMLDivElement>) => {
    event.preventDefault();
    const file = event.dataTransfer.files?.[0];
    if (file) loadLogoImage(file);
  }, [loadLogoImage]);

  const handleInjectLogo = useCallback(async () => {
    const canvas = canvasRef.current;
    if (!canvas || !imageLoaded) {
      notify("Please load an image first.", "error");
      return;
    }
    setIsInjectingLogo(true);
    try {
      const context = canvas.getContext("2d");
      if (!context) throw new Error("Could not get 2D canvas context");
      const pixelBuffer = Array.from(context.getImageData(0, 0, 720, 1280).data);
      notify(await invoke<string>("cmd_write_bootlogo", { pixelsRgba: pixelBuffer }), "success");
    } catch (error) {
      notify(`Logo injection failed: ${error}`, "error");
    } finally {
      setIsInjectingLogo(false);
    }
  }, [imageLoaded, notify]);

  return {
    activeSubTab,
    setActiveSubTab,
    message,
    imageLoaded,
    isInjectingLogo,
    canvasRef,
    fileInputRef,
    handleLogoDrop,
    handleLogoFileChange,
    handleInjectLogo,
    securityLoading,
    dnsStatus,
    runSecurityAudit,
    benchLoading,
    benchResult,
    runStorageBenchmark,
    biosLoading,
    biosList,
    runBiosDoctor,
    sysmodulesList,
    sysmodulesLoading,
    loadSysmodules,
    handleToggleSysmodule,
    backupLoading,
    backupProgress,
    handleCreateBackup,
    handleRestoreBackup,
    preflightLoading,
    preflightReport,
    runPreflight,
  };
}
