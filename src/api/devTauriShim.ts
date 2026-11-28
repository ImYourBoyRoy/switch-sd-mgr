// ./src/api/devTauriShim.ts
/**
 * Development only (vite dev server with `?mock=1`): answers the older tool screens' Tauri commands with demo data, so every
 * screen can be looked at and tested in a plain browser. It is never part of the production build (main.tsx imports it behind
 * `import.meta.env.DEV`). The game screens do not use it: they have their own mock engine (mockApi.ts).
 */
const sources = [
  { id: "atmosphere", name: "Atmosphere", source: { type: "github_release", repo: "Atmosphere-NX/Atmosphere" }, install_phase: "core_cfw", install_priority: 10, category: "Custom firmware", description: "The custom firmware that runs on the console.", _installed: true, _installed_version: "1.9.1" },
  { id: "hekate", name: "Hekate", source: { type: "github_release", repo: "CTCaer/hekate" }, install_phase: "bootloader", install_priority: 20, category: "Bootloader", description: "The boot menu.", _installed: true, _installed_version: "6.3.0" },
  { id: "tesla", name: "Tesla Menu", source: { type: "github_release", repo: "WerWolv/Tesla-Menu" }, install_priority: 100, category: "Overlay", description: "An overlay menu you open anywhere.", _installed: false },
  { id: "sys-clk", name: "sys-clk", source: { type: "github_release", repo: "retronx-team/sys-clk" }, install_priority: 100, category: "Sysmodule", description: "Change the clock speed per game.", _installed: true, _installed_version: "2.0.0" },
];

const updates = [
  { id: "atmosphere", name: "Atmosphere", local_version: "1.9.1", remote_version: "1.9.2", status: "update_available", has_update: true, installed: true, install_phase: "core_cfw", install_priority: 10, phase_label: "Core CFW" },
  { id: "hekate", name: "Hekate", local_version: "6.3.0", remote_version: "6.3.0", status: "up_to_date", has_update: false, installed: true, install_phase: "bootloader", install_priority: 20, phase_label: "Bootloader" },
  { id: "tesla", name: "Tesla Menu", local_version: "", remote_version: "1.2.3", status: "not_installed", has_update: false, installed: false, install_priority: 100, phase_label: "Standard" },
  { id: "sys-clk", name: "sys-clk", local_version: "2.0.0", remote_version: "2.0.0", status: "up_to_date", has_update: false, installed: true, install_priority: 100, phase_label: "Standard" },
];

const plan = (mode: string) => {
  const entries = updates.filter((u) => (mode === "updates" ? u.has_update : !u.installed || u.has_update)).map((u) => ({ id: u.id, name: u.name, status: u.status, phase: u.install_phase ?? "standard", phase_label: u.phase_label, priority: u.install_priority, installed: u.installed, has_update: u.has_update, local_version: u.local_version, remote_version: u.remote_version }));
  return { mode, total_count: entries.length, entries, phase_summary: [{ phase: "core_cfw", label: "Core CFW", count: entries.filter((e) => e.phase === "core_cfw").length }, { phase: "standard", label: "Standard", count: entries.filter((e) => e.phase !== "core_cfw").length }] };
};

const handlers: Record<string, (args: Record<string, unknown>) => unknown> = {
  cmd_get_ui_settings: () => ({ theme: "dark", walkthrough_completed: true, payload_output_enabled: true, payload_naming_template: "{folder}/payload.bin", backup_before_config_apply: false }),
  cmd_set_ui_settings: () => ({ theme: "dark", walkthrough_completed: true, payload_output_enabled: true, payload_naming_template: "{folder}/payload.bin", backup_before_config_apply: false }),
  cmd_get_paths: () => ({ workspace_root: "/home/demo/switch-sd-mgr", data_root: "/home/demo/switch-sd-mgr/data", custom_stuff_root: "/home/demo/switch-sd-mgr/custom_stuff", sd_root: "/media/demo/SWITCHTEST", rcm_root: "/media/demo/RCMLoader", target_mode: "mounted" }),
  cmd_validate_workspace: () => ({ missing_tracked_files: 0, issues: [] }),
  cmd_list_sources: () => sources,
  cmd_check_updates: () => updates,
  cmd_get_cached_updates: () => updates,
  cmd_get_install_plan: (a) => plan(String(a.mode)),
  cmd_get_global_blacklist: () => ["*.md", "README*"],
  cmd_detect_storage_targets: () => [{ path: "/media/demo/SWITCHTEST", label: "SWITCHTEST", kind: "sd_card", reason: "Looks like a Switch card", can_eject: true }, { path: "/media/demo/RCMLoader", label: "RCMLoader One", kind: "rcm_loader", reason: "RCM loader layout", can_eject: true }],
  cmd_get_installed_homebrew: () => ({ "/switch/Checkpoint/Checkpoint.nro": { title: "Checkpoint", author: "FlagBrew", version: "3.9.0", icon_path: null }, "/switch/NX-Shell/NX-Shell.nro": { title: "NX-Shell", author: "joel16", version: "4.0.1", icon_path: null }, "/switch/tinfoil/tinfoil.nro": { title: "A very long homebrew title that keeps going to test wrapping", author: "Someone", version: "", icon_path: null } }),
  cmd_list_configs: () => ({ hekate: { display_name: "Hekate settings", description: "hekate_ipl.ini", editable_as_text: true }, exosphere: { display_name: "Exosphere settings", description: "exosphere.ini", editable_as_text: true } }),
  cmd_get_config: () => ({ found: true, path: "/media/demo/SWITCHTEST/bootloader/hekate_ipl.ini", data: { path: "hekate_ipl.ini", sections_order: ["config"], sections: { config: { autoboot: { value: "0", value_type: "int", enabled: true }, bootwait: { value: "3", value_type: "int", enabled: true }, backlight: { value: "100", value_type: "int", enabled: false } } } } }),
  cmd_get_raw_config_payload: () => ({ found: true, path: "/media/demo/SWITCHTEST/bootloader/hekate_ipl.ini", content: "[config]\nautoboot=0\nbootwait=3\n", creation: { path: "", template_available: true, managed_content_available: false, recommended_mode: "template", recommended_label: "Use the template", helper_text: "" } }),
  cmd_list_sysmodules: () => [],
  cmd_get_atmosphere_version: () => "1.9.1",
  cmd_get_hekate_version: () => "6.3.0",
  cmd_app_update_check: () => ({ current: "7.0.0", latest: "7.1.0", newer: true, notes: "Demo update in the browser preview.", published_at: "2026-11-20", asset: "Switch-SD-Manager_Linux_Portable.tar.gz", has_checksums: true, releases_url: "", install: { kind: "portable", can_update_itself: true, reason: null, what_to_do: null } }),
  cmd_app_update_apply: () => ({ updated: true, from: "7.0.0", to: "7.1.0", asset: "x", sha256: "", replaced: "", previous_kept_as: null, restart_required: true, verify_hint: null }),
  cmd_queue_list: () => [],
  cmd_list_local_dir: () => [{ name: "switch", is_dir: true, size: 0 }, { name: "atmosphere", is_dir: true, size: 0 }, { name: "hbmenu.nro", is_dir: false, size: 540672 }, { name: "boot.ini", is_dir: false, size: 280 }],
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
