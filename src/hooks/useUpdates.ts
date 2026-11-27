// ./src/hooks/useUpdates.ts
/**
 * Owns update discovery, install planning, progress events, and local/remote execution state.
 * Mounted by App with log/refresh callbacks; uses Tauri IPC and serializes this hook's writes.
 * Verify with `npm run test:frontend`; stale reads and disposed listeners cannot publish state.
 */

import { useState, useMemo, useEffect, useCallback, useRef } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { UpdateResult, InstallPlanResponse, PostInstallSummary, ProgressPayload } from "../app-types";
import {
  assertBatchSucceeded, filterUpdates, getUpdateStats, groupUpdates, selectPlannedEntries,
} from "../utils/updates";
import type { InstallMode } from "../utils/updates";

interface ActiveOperation {
  kind: "scan" | "local" | "remote" | "post_install" | "reset";
  ids: Set<string>;
  errors: Set<string>;
}

export function useUpdates(
  addLog: (message: string, type?: "info" | "warn" | "error" | "success") => void,
  loadSources: () => Promise<void>,
  loadWorkspaceValidation: () => Promise<void>,
  loadHomebrew: () => Promise<void>,
  setProgress: (payload: ProgressPayload | null) => void,
) {
  const [updates, setUpdates] = useState<UpdateResult[]>([]);
  const [updateQuery, setUpdateQuery] = useState("");
  const [installPlanAll, setInstallPlanAll] = useState<InstallPlanResponse | null>(null);
  const [installPlanUpdates, setInstallPlanUpdates] = useState<InstallPlanResponse | null>(null);
  const [isSearching, setIsSearching] = useState(false);
  const [isUpdating, setIsUpdating] = useState(false);
  const [showSafeEjectReminder, setShowSafeEjectReminder] = useState(false);
  const [lastPostInstallSummary, setLastPostInstallSummary] = useState<PostInstallSummary | null>(null);
  const mounted = useRef(false);
  const updatesRequest = useRef(0);
  const plansRequest = useRef(0);
  const activeOperation = useRef<ActiveOperation | null>(null);
  const callbacks = useRef({ addLog, loadSources, loadWorkspaceValidation, loadHomebrew, setProgress });

  // App callbacks can change every render; keep one listener and use committed callbacks.
  useEffect(() => {
    callbacks.current = { addLog, loadSources, loadWorkspaceValidation, loadHomebrew, setProgress };
  }, [addLog, loadSources, loadWorkspaceValidation, loadHomebrew, setProgress]);

  const log = useCallback((message: string, type?: "info" | "warn" | "error" | "success") => {
    if (mounted.current) callbacks.current.addLog(message, type);
  }, []);

  const invalidatePlans = useCallback(() => {
    plansRequest.current += 1;
    setInstallPlanAll(null);
    setInstallPlanUpdates(null);
  }, []);

  const loadInstallPlans = useCallback(async () => {
    if (!mounted.current) return;
    invalidatePlans();
    const request = plansRequest.current;
    const modes = ["all", "updates"] as const;
    const results = await Promise.allSettled(modes.map(async (mode) =>
      invoke<InstallPlanResponse>("cmd_get_install_plan", { mode }),
    ));
    if (!mounted.current || request !== plansRequest.current) return;
    results.forEach((result, index) => {
      if (result.status === "fulfilled") {
        (index === 0 ? setInstallPlanAll : setInstallPlanUpdates)(result.value);
      } else {
        log(`Failed to load ${modes[index]} install plan: ${result.reason}`, "error");
      }
    });
  }, [invalidatePlans, log]);

  useEffect(() => {
    mounted.current = true;
    let disposed = false;
    let unlisten: (() => void) | undefined;
    const stopListening = async (stop: () => void) => {
      try {
        // Tauri's runtime returns a promise even though UnlistenFn is typed as void.
        await stop();
      } catch (error) {
        callbacks.current.addLog(`Failed to remove update progress listener: ${error}`, "error");
      }
    };
    void (async () => {
      try {
        const stop = await listen<ProgressPayload>("sd-updater://progress", (event) => {
          if (disposed) return;
          const payload = event.payload;
          const operation = activeOperation.current;
          callbacks.current.setProgress(payload);
          if (payload.stage === "update_error" || payload.stage === "error") {
            log(payload.message, "error");
            if (operation && (!payload.source_id || operation.ids.has(payload.source_id))) {
              operation.errors.add(payload.message);
            }
          }
          if (payload.stage === "update_success" && operation?.kind === "local"
            && payload.source_id && operation.ids.has(payload.source_id)) {
            setShowSafeEjectReminder(true);
            // Success events precede the backend cache write. Refresh only after IPC settles;
            // do not invent local versions or read a half-committed install plan here.
            updatesRequest.current += 1;
            invalidatePlans();
          }
        });
        if (disposed) await stopListening(stop);
        else unlisten = stop;
      } catch (error) {
        if (!disposed) log(`Failed to listen for update progress: ${error}`, "error");
      }
    })();

    return () => {
      disposed = true;
      mounted.current = false;
      updatesRequest.current += 1;
      plansRequest.current += 1;
      activeOperation.current = null;
      if (unlisten) void stopListening(unlisten);
    };
  }, [invalidatePlans, log]);

  const stats = useMemo(() => getUpdateStats(updates), [updates]);
  const filteredUpdates = useMemo(() => filterUpdates(updates, updateQuery), [updates, updateQuery]);
  const groupedUpdates = useMemo(() => groupUpdates(filteredUpdates), [filteredUpdates]);

  const readUpdates = useCallback(async (command: "cmd_get_cached_updates" | "cmd_check_updates") => {
    if (!mounted.current) return;
    const request = ++updatesRequest.current;
    invalidatePlans();
    try {
      const result = await invoke<UpdateResult[]>(command);
      if (!mounted.current || request !== updatesRequest.current) return;
      setUpdates(result);
      if (command === "cmd_check_updates") {
        const errors = result.filter((item) => item.status === "error").length;
        log(errors ? `Scan complete with ${errors} source error(s).` : "Scan complete.", errors ? "warn" : "success");
      }
    } catch (error) {
      if (!mounted.current || request !== updatesRequest.current) return;
      setUpdates([]);
      log(command === "cmd_check_updates"
        ? `Scan failed: ${error}`
        : `Failed to load cached updates: ${error}`, "error");
    }
    if (mounted.current && request === updatesRequest.current) await loadInstallPlans();
  }, [invalidatePlans, loadInstallPlans, log]);

  const loadCachedUpdates = async () => {
    // An older cache read must not supersede an explicit scan or a write's final refresh.
    if (!activeOperation.current) await readUpdates("cmd_get_cached_updates");
  };

  const beginOperation = (kind: ActiveOperation["kind"], ids: string[] = []) => {
    if (!mounted.current) return null;
    if (activeOperation.current) {
      log("Another update operation is still running. Wait for it to finish.", "warn");
      return null;
    }
    const operation: ActiveOperation = { kind, ids: new Set(ids), errors: new Set() };
    activeOperation.current = operation;
    updatesRequest.current += 1;
    if (kind === "scan") setIsSearching(true);
    else {
      setIsUpdating(true);
      if (kind !== "remote") invalidatePlans();
    }
    return operation;
  };

  const isCurrent = (operation: ActiveOperation) => mounted.current && activeOperation.current === operation;

  const finishOperation = (operation: ActiveOperation) => {
    if (!isCurrent(operation)) return;
    activeOperation.current = null;
    if (operation.kind === "scan") setIsSearching(false);
    else setIsUpdating(false);
    callbacks.current.setProgress(null);
  };

  const refreshLocalState = async (scan = false) => {
    if (!mounted.current) return;
    const refreshes = [
      ["updates", () => readUpdates(scan ? "cmd_check_updates" : "cmd_get_cached_updates")],
      ["sources", () => callbacks.current.loadSources()],
      ["homebrew", () => callbacks.current.loadHomebrew()],
      ["workspace validation", () => callbacks.current.loadWorkspaceValidation()],
    ] as const;
    const results = await Promise.allSettled(refreshes.map(async ([, refresh]) => refresh()));
    results.forEach((result, index) => {
      if (result.status === "rejected") {
        log(`Failed to refresh ${refreshes[index][0]}: ${result.reason}`, "error");
      }
    });
  };

  const fetchUpdates = async () => {
    const operation = beginOperation("scan");
    if (!operation) return;
    try {
      await readUpdates("cmd_check_updates");
    } finally {
      finishOperation(operation);
    }
  };

  // Called only after the shared operation lock has been acquired, including planning.
  const executeLocalUpdate = async (ids: string[], operation: ActiveOperation) => {
    operation.ids = new Set(ids);
    try {
      log(`Starting install queue for ${ids.length} source(s)...`);
      // Failed/rolled-back writes can still have touched the target: keep safe-eject advice.
      setShowSafeEjectReminder(true);
      const result = await invoke<unknown>("cmd_run_update", { ids });
      if (!isCurrent(operation)) return;
      assertBatchSucceeded(result, "local");
      if (operation.errors.size) throw new Error([...operation.errors].join("; "));
      log("Install queue complete.", "success");
    } catch (error) {
      if (isCurrent(operation)) log(`Update failed: ${error}`, "error");
    } finally {
      if (isCurrent(operation)) await refreshLocalState();
    }
  };

  const runUpdate = async (ids: string[]) => {
    const uniqueIds = [...new Set(ids)].filter((id) => id.trim());
    if (!uniqueIds.length) {
      log("Nothing to install right now.", "warn");
      return;
    }
    const operation = beginOperation("local", uniqueIds);
    if (!operation) return;
    try {
      await executeLocalUpdate(uniqueIds, operation);
    } finally {
      finishOperation(operation);
    }
  };

  const runRemoteUpdate = async (ids: string[], remoteRoot: string) => {
    const uniqueIds = [...new Set(ids)].filter((id) => id.trim());
    if (!uniqueIds.length) {
      log("Nothing to transfer right now.", "warn");
      return;
    }
    const operation = beginOperation("remote", uniqueIds);
    if (!operation) return;
    try {
      log(`Starting remote transfer for ${uniqueIds.length} source(s)...`);
      const result = await invoke<unknown>("cmd_run_remote_update", { ids: uniqueIds, remoteRoot });
      if (!isCurrent(operation)) return;
      assertBatchSucceeded(result, "remote");
      if (operation.errors.size) throw new Error([...operation.errors].join("; "));
      log("Remote transfer complete. Local workspace status remains unchanged.", "success");
    } catch (error) {
      if (isCurrent(operation)) log(`Remote transfer failed: ${error}`, "error");
    } finally {
      finishOperation(operation);
    }
  };

  const runPlannedUpdate = async (mode: InstallMode) => {
    const operation = beginOperation("local");
    if (!operation) return;
    try {
      const plan = await invoke<InstallPlanResponse>("cmd_get_install_plan", { mode });
      if (!isCurrent(operation)) return;
      const entries = selectPlannedEntries(plan.entries, mode);
      if (!entries.length) {
        log(mode === "all" ? "Nothing to install right now." : "No update-ready packages found.", "warn");
        return;
      }
      const orderPreview = entries.slice(0, 4).map((entry) => entry.name).join(" → ");
      log(`Planned ${mode === "all" ? "install" : "update"} order: ${orderPreview}${entries.length > 4 ? "..." : ""}`);
      await executeLocalUpdate(entries.map((entry) => entry.id), operation);
    } catch (error) {
      if (isCurrent(operation)) log(`Failed to build install plan: ${error}`, "error");
    } finally {
      finishOperation(operation);
    }
  };

  const syncCustomStuff = async () => {
    const operation = beginOperation("post_install");
    if (!operation) return;
    callbacks.current.setProgress({ stage: "post_install", message: "Applying custom file overrides to target SD..." });
    try {
      const files = await invoke<string[]>("cmd_sync_custom_stuff");
      if (!isCurrent(operation)) return;
      log(`Applied ${files.length} post-install file(s).`, "success");
      if (files.length) setShowSafeEjectReminder(true);
    } catch (error) {
      if (isCurrent(operation)) {
        setShowSafeEjectReminder(true);
        log(`Sync post-install files failed: ${error}`, "error");
      }
    } finally {
      if (isCurrent(operation)) await refreshLocalState();
      finishOperation(operation);
    }
  };

  const applyPostInstallActions = async () => {
    const operation = beginOperation("post_install");
    if (!operation) return;
    setLastPostInstallSummary(null);
    callbacks.current.setProgress({ stage: "post_install", message: "Running config validations & post-install updates..." });
    try {
      const summary = await invoke<PostInstallSummary>("cmd_run_post_install_actions");
      if (!isCurrent(operation)) return;
      setLastPostInstallSummary(summary);
      log(
        `Post-install actions complete: ${summary.defaults_enforced} config target(s) updated, ${summary.override_files_applied} override file(s) applied.`,
        "success",
      );
      if (summary.override_files_applied || summary.defaults_enforced) setShowSafeEjectReminder(true);
    } catch (error) {
      if (isCurrent(operation)) {
        setShowSafeEjectReminder(true);
        log(`Post-install actions failed: ${error}`, "error");
      }
    } finally {
      if (isCurrent(operation)) await refreshLocalState();
      finishOperation(operation);
    }
  };

  const resetManifest = async () => {
    const operation = beginOperation("reset");
    if (!operation) return;
    try {
      await invoke("cmd_reset_manifest");
      if (isCurrent(operation)) log("Manifest reset.", "warn");
    } catch (error) {
      if (isCurrent(operation)) log(`Manifest reset failed: ${error}`, "error");
    } finally {
      if (isCurrent(operation)) await refreshLocalState(true);
      finishOperation(operation);
    }
  };

  return {
    updates,
    setUpdates,
    updateQuery,
    setUpdateQuery,
    installPlanAll,
    setInstallPlanAll,
    installPlanUpdates,
    setInstallPlanUpdates,
    isSearching,
    setIsSearching,
    isUpdating,
    setIsUpdating,
    showSafeEjectReminder,
    setShowSafeEjectReminder,
    lastPostInstallSummary,
    stats,
    filteredUpdates,
    groupedUpdates,
    loadInstallPlans,
    loadCachedUpdates,
    fetchUpdates,
    runUpdate,
    runRemoteUpdate,
    runPlannedUpdate,
    syncCustomStuff,
    applyPostInstallActions,
    resetManifest,
  };
}
