// ./src/api/devTauriShim.ts
/**
 * Development only (vite dev server with `?mock=1`): answers the Tauri commands that Settings and the first-run setup call with demo data, so
 * every screen can be looked at and tested in a plain browser. It is never part of the production build (main.tsx imports it behind
 * `import.meta.env.DEV`). The game screens do not use it: they have their own mock engine (mockApi.ts).
 */
import { createBootMock } from "./mockBoot";
import type { BootChange } from "./bootTypes";
import { createOwnMock } from "./mockOwn";

const boot = createBootMock(() => true);
const own = createOwnMock();
const ownReq = (args: Record<string, unknown>) => (args.request ?? {}) as { card?: string; confirm?: string; replace_different?: boolean };
const bootCard = (args: Record<string, unknown>) => String((args.request as { card?: string } | undefined)?.card ?? "card:SWITCHTEST");

const handlers: Record<string, (args: Record<string, unknown>) => unknown> = {
  cmd_get_ui_settings: () => ({ theme: "dark", walkthrough_completed: true, payload_output_enabled: true, payload_naming_template: "{folder}/payload.bin", backup_before_config_apply: false }),
  cmd_set_ui_settings: () => ({ theme: "dark", walkthrough_completed: true, payload_output_enabled: true, payload_naming_template: "{folder}/payload.bin", backup_before_config_apply: false }),
  cmd_get_paths: () => ({ workspace_root: "/home/demo/switch-sd-mgr", data_root: "/home/demo/switch-sd-mgr/data", custom_stuff_root: "/home/demo/switch-sd-mgr/custom_stuff", sd_root: "/media/demo/SWITCHTEST", rcm_root: "/media/demo/RCMLoader", target_mode: "mounted" }),
  cmd_set_paths: () => null,
  cmd_restore_default_sources: () => 48,
  cmd_import_sources_file: () => 3,
  cmd_open_external: () => null,
  cmd_open_path_in_file_manager: () => null,
  cmd_app_update_check: () => ({ current: "7.0.0", latest: "7.1.0", newer: true, notes: "Demo update in the browser preview.", published_at: "2026-11-20", asset: "Switch-SD-Manager_Linux_Portable.tar.gz", has_checksums: true, releases_url: "", install: { kind: "portable", can_update_itself: true, reason: null, what_to_do: null } }),
  cmd_app_update_apply: () => ({ updated: true, from: "7.0.0", to: "7.1.0", asset: "x", sha256: "", replaced: "", previous_kept_as: null, restart_required: true, verify_hint: null }),
  cmd_queue_list: () => [],
  cmd_boot_menu_status: (args) => boot.status(bootCard(args), true, false),
  cmd_boot_menu_plan: (args) => {
    const { card, ...change } = (args.request ?? {}) as { card: string } & BootChange;
    return boot.plan(card, change as BootChange);
  },
  cmd_boot_menu_apply: (args) => boot.apply(bootCard(args), String((args.request as { confirm?: string }).confirm)),
  cmd_boot_menu_undo: (args) => boot.undo(bootCard(args), String((args.request as { confirm?: string }).confirm)),
  cmd_own_files_status: (args) => own.status(bootCard(args), true, false),
  cmd_own_files_plan: (args) => own.plan(bootCard(args), ownReq(args).replace_different === true),
  cmd_own_files_apply: (args) => own.apply(bootCard(args), String(ownReq(args).confirm)),
  cmd_own_files_undo: (args) => own.undo(bootCard(args), String(ownReq(args).confirm)),
  cmd_own_files_save_plan: (args) => own.savePlan(bootCard(args)),
  cmd_own_files_save: (args) => own.save(bootCard(args)),
};

/** Installs a fake Tauri bridge when the page runs in a plain browser. */
export function installDevTauriShim() {
  const w = window as unknown as { __TAURI_INTERNALS__?: unknown };
  if (w.__TAURI_INTERNALS__) return;
  let callbacks = 0;
  (window as unknown as Record<string, unknown>).__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener: () => undefined };
  w.__TAURI_INTERNALS__ = {
    transformCallback: () => (callbacks += 1),
    unregisterCallback: () => undefined,
    convertFileSrc: (path: string) => path,
    invoke: async (cmd: string, args: Record<string, unknown> = {}) => {
      if (cmd.startsWith("plugin:event|")) return 1;
      const handler = handlers[cmd];
      if (!handler) throw `The demo has no answer for ${cmd}.`;
      return handler(args);
    },
  };
}
