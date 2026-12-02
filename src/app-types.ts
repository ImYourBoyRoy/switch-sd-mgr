// ./src/app-types.ts
/** Shared React view contracts and the small data shapes of the shell (the screens, the activity log, the app's folders and settings). */

export type ThemeMode = "dark" | "light";
export type LogType = "info" | "warn" | "error" | "success";
/** The screens the sidebar can show: the card home, the two things to keep current, the games, the care of the card, then Settings and Help. */
export type ActiveTab = "mysd" | "homebrew" | "boot" | "system" | "games" | "makeroom" | "cardhealth" | "backups" | "restore" | "clone" | "queue" | "settings" | "help";

export interface LogEntry {
  message: string;
  type: LogType;
  timestamp: string;
}

export interface PathConfig {
  workspace_root: string;
  data_root: string;
  custom_stuff_root: string;
  sd_root: string;
  rcm_root: string;
  boot_bin_root?: string;
  target_mode: string;
}

export interface ProgressPayload {
  stage: string;
  message: string;
  source_id?: string;
  current?: number;
  total?: number;
}

export interface UiSettings {
  theme: ThemeMode;
  walkthrough_completed: boolean;
  payload_output_enabled: boolean;
  payload_naming_template: string;
  backup_before_config_apply: boolean;
  /** The one setting for "check for updates automatically at start" (engine default: on). Optional so an older engine still loads. */
  update_check?: boolean;
  /** "Look up game and extra names online" (engine default: off). Optional so an older engine still loads. */
  online_names?: boolean;
}
