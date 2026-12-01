// src/hooks/useWorkspace.ts
// ./src/hooks/useWorkspace.ts
/** Owns the workspace folders (where this app keeps its own files), read and changed from Settings and the first-run setup. */
import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import type { PathConfig } from "../app-types";

export function useWorkspace(addLog: (message: string, type?: "info" | "warn" | "error" | "success") => void) {
  const [pathConfig, setPathConfig] = useState<PathConfig | null>(null);

  const loadPaths = async () => {
    const paths = await invoke<PathConfig>("cmd_get_paths");
    setPathConfig(paths);
  };

  const savePaths = async (next: Partial<PathConfig>) => {
    await invoke("cmd_set_paths", {
      dataRoot: next.data_root ?? null,
      customRoot: next.custom_stuff_root ?? null,
      sdRoot: next.sd_root ?? null,
      rcmRoot: next.rcm_root ?? null,
    });
    await loadPaths();
    addLog("Workspace paths updated.", "success");
  };

  const choosePath = async (key: keyof PathConfig) => {
    const selected = await open({ directory: true, multiple: false });
    if (selected) {
      await savePaths({ [key]: selected as string } as Partial<PathConfig>);
    }
  };

  return { pathConfig, loadPaths, choosePath };
}
