// ./src/hooks/useUpdates.lifecycle.test.ts
// @vitest-environment jsdom
/**
 * Exercises real React effects, StrictMode cleanup, request ordering, and scan state.
 * Run `npm run test:frontend`; Tauri boundaries are controlled using deferred promises.
 */

import { act } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import {
  callbacks, commandCalls, deferred, emitProgress, handlers, ipc, listeners, plan, renderUpdates, update,
} from "./useUpdates.test-support";
import type { InstallPlanResponse, UpdateResult } from "../app-types";

describe("update listener lifecycle", () => {
  it("cleans up both StrictMode subscriptions, ignores disposed events, and uses new callbacks", async () => {
    const hook = await renderUpdates();
    expect(listeners).toHaveLength(2);
    expect(listeners[0].stop).toHaveBeenCalledOnce();
    const newProgress = vi.fn();
    hook.rerender({ ...callbacks, setProgress: newProgress });
    expect(ipc.listen).toHaveBeenCalledTimes(2);
    emitProgress({ stage: "scan", message: "stale" }, 0);
    expect(callbacks.setProgress).not.toHaveBeenCalled();
    expect(newProgress).not.toHaveBeenCalled();
    emitProgress({ stage: "scan", message: "latest" });
    expect(newProgress).toHaveBeenCalledWith({ stage: "scan", message: "latest" });
    hook.unmount();
    emitProgress({ stage: "scan", message: "after unmount" });
    expect(newProgress).toHaveBeenCalledTimes(1);
    expect(listeners[1].stop).toHaveBeenCalledOnce();
  });

  it("reports subscription rejection without an unhandled promise", async () => {
    ipc.listen.mockRejectedValue(new Error("listener denied"));
    await renderUpdates();
    expect(callbacks.addLog).toHaveBeenCalledWith(expect.stringContaining("listener denied"), "error");
  });

  it("disposes a late subscription and catches asynchronous cleanup errors", async () => {
    const pending = deferred<() => void>();
    const stop = vi.fn().mockRejectedValue(new Error("unlisten denied"));
    ipc.listen.mockReturnValue(pending.promise);
    const hook = await renderUpdates(false);
    hook.unmount();
    await act(async () => pending.resolve(stop));
    expect(stop).toHaveBeenCalledOnce();
    expect(callbacks.addLog).toHaveBeenCalledWith(expect.stringContaining("unlisten denied"), "error");
  });

  it("catches synchronous cleanup throws and suppresses late registration failures", async () => {
    const stop = vi.fn(() => { throw new Error("cleanup failed"); });
    ipc.listen.mockResolvedValue(stop);
    const hook = await renderUpdates(false);
    hook.unmount();
    expect(callbacks.addLog).toHaveBeenCalledWith(expect.stringContaining("cleanup failed"), "error");
    callbacks.addLog.mockClear();
    const pending = deferred<() => void>();
    ipc.listen.mockReturnValue(pending.promise);
    const other = await renderUpdates(false);
    other.unmount();
    await act(async () => pending.reject(new Error("late failure")));
    expect(callbacks.addLog).not.toHaveBeenCalled();
  });
});

describe("update reads and install plans", () => {
  it("publishes scan records, derives live selectors, and refreshes both plans", async () => {
    handlers.set("cmd_check_updates", () => [update(), update("broken", "error")]);
    const { result } = await renderUpdates();
    await act(async () => result.current.fetchUpdates());
    expect(result.current.stats).toEqual({ total: 2, installed: 2, updateCount: 1, notInstalled: 0 });
    expect(result.current.installPlanAll?.mode).toBe("all");
    expect(result.current.installPlanUpdates?.mode).toBe("updates");
    expect(callbacks.addLog).toHaveBeenCalledWith("Scan complete with 1 source error(s).", "warn");
    expect(result.current.isSearching).toBe(false);
    expect(callbacks.setProgress).toHaveBeenLastCalledWith(null);
    act(() => result.current.setUpdateQuery(" BROKEN "));
    expect(result.current.filteredUpdates.map((item) => item.id)).toEqual(["broken"]);
    expect(result.current.groupedUpdates.map((section) => section.key)).toEqual(["attention"]);
  });

  it("keeps successful scan/cache results when one plan fails and clears the stale failed plan", async () => {
    const { result } = await renderUpdates();
    await act(async () => result.current.loadCachedUpdates());
    expect(result.current.installPlanUpdates).not.toBeNull();
    handlers.set("cmd_get_install_plan", (args) => {
      if (args.mode === "updates") throw new Error("plan unavailable");
      return plan("all");
    });
    await act(async () => result.current.fetchUpdates());
    expect(result.current.updates).toEqual([update()]);
    expect(result.current.installPlanAll).toEqual(plan());
    expect(result.current.installPlanUpdates).toBeNull();
    expect(callbacks.addLog).toHaveBeenCalledWith("Scan complete.", "success");
    expect(callbacks.addLog).toHaveBeenCalledWith(expect.stringContaining("updates install plan"), "error");
    expect(callbacks.addLog).not.toHaveBeenCalledWith(expect.stringContaining("Scan failed"), "error");
  });

  it("reports cache and scan failures, still attempts plans, and clears stale records", async () => {
    const { result } = await renderUpdates();
    await act(async () => result.current.loadCachedUpdates());
    handlers.set("cmd_get_cached_updates", () => { throw new Error("cache failed"); });
    await act(async () => result.current.loadCachedUpdates());
    expect(result.current.updates).toEqual([]);
    expect(callbacks.addLog).toHaveBeenCalledWith(expect.stringContaining("cache failed"), "error");
    handlers.set("cmd_check_updates", () => { throw new Error("network down"); });
    handlers.set("cmd_get_install_plan", () => { throw new Error("plan failed"); });
    await act(async () => result.current.fetchUpdates());
    expect(result.current.isSearching).toBe(false);
    expect(result.current.installPlanAll).toBeNull();
    expect(result.current.installPlanUpdates).toBeNull();
    expect(callbacks.addLog).toHaveBeenCalledWith(expect.stringContaining("Scan failed: Error: network down"), "error");
  });

  it.each([false, true])("ignores an older cached response/rejection after a newer scan (reject=%s)", async (reject) => {
    const pending = deferred<UpdateResult[]>();
    handlers.set("cmd_get_cached_updates", () => pending.promise);
    handlers.set("cmd_check_updates", () => [update("new")]);
    const { result } = await renderUpdates();
    let oldRead!: Promise<void>;
    act(() => { oldRead = result.current.loadCachedUpdates(); });
    await act(async () => result.current.fetchUpdates());
    await act(async () => {
      if (reject) pending.reject(new Error("obsolete failure"));
      else pending.resolve([update("old")]);
      await oldRead;
    });
    expect(result.current.updates).toEqual([update("new")]);
    expect(commandCalls("cmd_get_install_plan")).toHaveLength(2);
    expect(callbacks.addLog).not.toHaveBeenCalledWith(expect.stringContaining("obsolete failure"), "error");
  });

  it("allows only the latest cache request to publish, even if it completes first", async () => {
    const pending = deferred<UpdateResult[]>();
    handlers.set("cmd_get_cached_updates", () => pending.promise);
    const { result } = await renderUpdates();
    let first!: Promise<void>;
    act(() => { first = result.current.loadCachedUpdates(); });
    handlers.set("cmd_get_cached_updates", () => [update("latest")]);
    await act(async () => result.current.loadCachedUpdates());
    await act(async () => { pending.resolve([update("old")]); await first; });
    expect(result.current.updates).toEqual([update("latest")]);
  });

  it("keeps the latest plans when old requests settle later, including rejection", async () => {
    const oldAll = deferred<InstallPlanResponse>();
    const oldUpdates = deferred<InstallPlanResponse>();
    handlers.set("cmd_get_install_plan", (args) => args.mode === "all" ? oldAll.promise : oldUpdates.promise);
    const { result } = await renderUpdates();
    let first!: Promise<void>;
    act(() => { first = result.current.loadInstallPlans(); });
    handlers.set("cmd_get_install_plan", (args) => plan(String(args.mode), []));
    await act(async () => result.current.loadInstallPlans());
    await act(async () => {
      oldAll.resolve(plan());
      oldUpdates.reject(new Error("stale plans"));
      await first;
    });
    expect(result.current.installPlanAll).toEqual(plan("all", []));
    expect(result.current.installPlanUpdates).toEqual(plan("updates", []));
    expect(callbacks.addLog).not.toHaveBeenCalledWith(expect.stringContaining("stale plans"), "error");
  });

  it("invalidates old plans at the start of a new read, not just when it completes", async () => {
    const oldPlan = deferred<InstallPlanResponse>();
    handlers.set("cmd_get_install_plan", () => oldPlan.promise);
    const { result } = await renderUpdates();
    let first!: Promise<void>;
    act(() => { first = result.current.loadInstallPlans(); });
    const scan = deferred<UpdateResult[]>();
    handlers.set("cmd_check_updates", () => scan.promise);
    let second!: Promise<void>;
    act(() => { second = result.current.fetchUpdates(); });
    await act(async () => { oldPlan.resolve(plan()); await first; });
    expect(result.current.installPlanAll).toBeNull();
    handlers.set("cmd_get_install_plan", (args) => plan(String(args.mode), []));
    await act(async () => { scan.resolve([]); await second; });
    expect(result.current.installPlanAll).toEqual(plan("all", []));
  });

  it("blocks duplicate scans, cached reads, and writes while searching without clearing progress", async () => {
    const pending = deferred<UpdateResult[]>();
    handlers.set("cmd_check_updates", () => pending.promise);
    const { result } = await renderUpdates();
    let scan!: Promise<void>;
    act(() => { scan = result.current.fetchUpdates(); });
    expect(result.current.isSearching).toBe(true);
    emitProgress({ stage: "scan", message: "busy" });
    await act(async () => {
      await result.current.fetchUpdates();
      await result.current.loadCachedUpdates();
      await result.current.runUpdate(["atmosphere"]);
    });
    expect(commandCalls("cmd_check_updates")).toHaveLength(1);
    expect(commandCalls("cmd_get_cached_updates")).toHaveLength(0);
    expect(commandCalls("cmd_run_update")).toHaveLength(0);
    expect(result.current.isSearching).toBe(true);
    expect(callbacks.setProgress).not.toHaveBeenCalledWith(null);
    await act(async () => { pending.resolve([]); await scan; });
    expect(result.current.isSearching).toBe(false);
  });

  it("does not publish pending reads/plans or start requests after unmount", async () => {
    const pending = deferred<UpdateResult[]>();
    const pendingPlan = deferred<InstallPlanResponse>();
    handlers.set("cmd_check_updates", () => pending.promise);
    handlers.set("cmd_get_install_plan", () => pendingPlan.promise);
    const hook = await renderUpdates();
    let scan!: Promise<void>;
    let plans!: Promise<void>;
    act(() => { scan = hook.result.current.fetchUpdates(); plans = hook.result.current.loadInstallPlans(); });
    const actions = hook.result.current;
    hook.unmount();
    await act(async () => {
      pending.resolve([update()]);
      pendingPlan.resolve(plan());
      await Promise.all([scan, plans]);
      await actions.fetchUpdates();
      await actions.loadCachedUpdates();
      await actions.loadInstallPlans();
    });
    expect(callbacks.addLog).not.toHaveBeenCalled();
    expect(callbacks.setProgress).not.toHaveBeenCalled();
    expect(commandCalls("cmd_check_updates")).toHaveLength(1);
    expect(commandCalls("cmd_get_cached_updates")).toHaveLength(0);
  });
});
