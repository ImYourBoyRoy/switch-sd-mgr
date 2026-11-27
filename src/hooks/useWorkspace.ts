// src/hooks/useWorkspace.ts
// ./src/hooks/useWorkspace.ts
/** Owns workspace path, removable-target, and initialization state. */
import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { open, ask } from "@tauri-apps/plugin-dialog";
import type { PathConfig, WorkspaceValidation, DetectedStorageTarget } from "../app-types";

export function useWorkspace(addLog: (message: string, type?: "info" | "warn" | "error" | "success") => void) {
  const [pathConfig, setPathConfig] = useState<PathConfig | null>(null);
  const [workspaceValidation, setWorkspaceValidation] = useState<WorkspaceValidation | null>(null);
  const [storageTargets, setStorageTargets] = useState<DetectedStorageTarget[]>([]);

  const loadPaths = async () => {
    const paths = await invoke<PathConfig>("cmd_get_paths");
    setPathConfig(paths);
  };

  const loadWorkspaceValidation = async () => {
    setWorkspaceValidation(await invoke<WorkspaceValidation>("cmd_validate_workspace"));
  };

  const loadStorageTargets = async () => {
    setStorageTargets(await invoke<DetectedStorageTarget[]>("cmd_detect_storage_targets"));
  };

  const savePaths = async (next: Partial<PathConfig>) => {
    await invoke("cmd_set_paths", {
      dataRoot: next.data_root ?? null,
      customRoot: next.custom_stuff_root ?? null,
      sdRoot: next.sd_root ?? null,
      rcmRoot: next.rcm_root ?? null,
    });
    await loadPaths();
    await loadWorkspaceValidation();
    addLog("Workspace paths updated.", "success");
  };

  const choosePath = async (key: keyof PathConfig) => {
    const selected = await open({ directory: true, multiple: false });
    if (selected) {
      await savePaths({ [key]: selected as string } as Partial<PathConfig>);
    }
  };

  const wipeTargets = async () => {
    const confirmed = await ask(
      "This will perform a clean reset of Atmosphere and Hekate.\n\n" +
      "Folders that will be deleted:\n" +
      "• sd:/atmosphere/\n" +
      "• sd:/bootloader/\n" +
      "• boot_bin:/ATMOSPHERE_HEKATE/, /REINX/, /SXOS/, /USER1/, /USER2/, /IAP/\n\n" +
      "Files that will be deleted:\n" +
      "• sd:/hbmenu.nro, boot.dat, payload.bin, subloader.bin, exosphere.ini, default.txt, loader.ini\n" +
      "• sd:/hekate_ctcaer_*.bin\n" +
      "• boot_bin:/payload.bin\n" +
      "• Any individual files installed by this app (e.g., in sd:/switch/)\n\n" +
      "All other folders (Nintendo, emummc, themes, and your manual homebrews/ROMs) will be completely preserved.\n\n" +
      "Are you sure you want to proceed?",
      {
        title: "Wipe Targets",
        kind: "warning",
        okLabel: "Yes, Wipe Targets",
        cancelLabel: "Cancel",
      }
    );

    if (confirmed) {
      await invoke("cmd_wipe_sd");
      await loadWorkspaceValidation();
      addLog("SD target and Boot Bin output wiped.", "warn");
    }
  };

  return {
    pathConfig,
    setPathConfig,
    workspaceValidation,
    setWorkspaceValidation,
    storageTargets,
    setStorageTargets,
    loadPaths,
    loadWorkspaceValidation,
    loadStorageTargets,
    choosePath,
    savePaths,
    wipeTargets,
  };
}
