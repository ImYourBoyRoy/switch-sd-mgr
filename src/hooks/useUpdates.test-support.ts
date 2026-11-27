// ./src/hooks/useUpdates.test-support.ts
/**
 * Real React/DOM hook harness shared by update lifecycle and command tests.
 * Used by `npm run test:frontend`; mocks only Tauri IPC/events and application refresh callbacks.
 */

import { act, cleanup, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, vi } from "vitest";
import type { EventCallback } from "@tauri-apps/api/event";
import type { InstallPlanEntry, InstallPlanResponse, ProgressPayload, UpdateResult } from "../app-types";
import { useUpdates } from "./useUpdates";

const mocks = vi.hoisted(() => ({ invoke: vi.fn(), listen: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: mocks.listen }));
export const ipc = mocks;

export function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason: unknown) => void;
  const promise = new Promise<T>((resolvePromise, rejectPromise) => {
    resolve = resolvePromise;
    reject = rejectPromise;
  });
  return { promise, resolve, reject };
}

export const update = (id = "atmosphere", status = "update_available"): UpdateResult => ({
  id, name: id, local_version: "1", remote_version: "2", status,
  installed: status !== "not_installed", has_update: status === "update_available",
});

export const entry = (id = "atmosphere", status = "update_available"): InstallPlanEntry => ({
  ...update(id, status), phase: "core_cfw", phase_label: "Core CFW", priority: 0,
});

export const plan = (mode = "all", entries = [entry()]): InstallPlanResponse => ({
  mode, entries, total_count: entries.length, phase_summary: [],
});

export const callbacks = {
  addLog: vi.fn(),
  loadSources: vi.fn<() => Promise<void>>(),
  loadWorkspaceValidation: vi.fn<() => Promise<void>>(),
  loadHomebrew: vi.fn<() => Promise<void>>(),
  setProgress: vi.fn<(payload: ProgressPayload | null) => void>(),
};

export const handlers = new Map<string, (args: Record<string, unknown>) => unknown>();
export const listeners: { handler: EventCallback<ProgressPayload>; stop: ReturnType<typeof vi.fn> }[] = [];

beforeEach(() => {
  vi.resetAllMocks();
  handlers.clear();
  listeners.length = 0;
  callbacks.loadSources.mockResolvedValue();
  callbacks.loadWorkspaceValidation.mockResolvedValue();
  callbacks.loadHomebrew.mockResolvedValue();
  handlers.set("cmd_get_cached_updates", () => [update()]);
  handlers.set("cmd_check_updates", () => [update()]);
  handlers.set("cmd_get_install_plan", (args) => plan(String(args.mode)));
  handlers.set("cmd_run_update", () => "Batch Update Complete");
  handlers.set("cmd_run_remote_update", () => "Remote transfer complete. Local manifest was not modified.");
  handlers.set("cmd_sync_custom_stuff", () => ["sd/config.ini"]);
  handlers.set("cmd_run_post_install_actions", () => ({
    defaults_enforced: 1, override_files_applied: 1, applied_files: ["sd/config.ini"],
  }));
  handlers.set("cmd_reset_manifest", () => undefined);
  ipc.invoke.mockImplementation(async (command: string, args = {}) => {
    const handler = handlers.get(command);
    if (!handler) throw new Error(`Unexpected IPC command: ${command}`);
    return handler(args);
  });
  ipc.listen.mockImplementation(async (_name: string, handler: EventCallback<ProgressPayload>) => {
    const stop = vi.fn();
    listeners.push({ handler, stop });
    return stop;
  });
});

afterEach(async () => {
  cleanup();
  await act(async () => {});
});

export async function renderUpdates(reactStrictMode = true) {
  const hook = renderHook((props) => useUpdates(
    props.addLog, props.loadSources, props.loadWorkspaceValidation, props.loadHomebrew, props.setProgress,
  ), { initialProps: callbacks, reactStrictMode });
  await act(async () => {});
  return hook;
}

export function emitProgress(payload: ProgressPayload, index = listeners.length - 1) {
  act(() => listeners[index].handler({ event: "sd-updater://progress", id: index, payload }));
}

export const commandCalls = (command: string) => ipc.invoke.mock.calls.filter(([name]) => name === command);
