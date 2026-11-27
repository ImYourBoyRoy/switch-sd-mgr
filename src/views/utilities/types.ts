// ./src/views/utilities/types.ts
/**
 * Shared data contracts for the CFW utilities surface.
 * These types keep the view, service hook, and focused panels independent.
 */

export interface DnsStatus {
  static_default_blocked: boolean;
  static_emummc_blocked: boolean;
  live_pc_blocked: boolean;
  static_default_status: "blocked" | "reachable" | "dns_failure" | "inconclusive";
  static_emummc_status: "blocked" | "reachable" | "dns_failure" | "inconclusive";
  live_pc_status: "blocked" | "reachable" | "dns_failure" | "inconclusive";
  checked_domains: string[];
}

export interface BenchmarkResult {
  write_speed_mbs: number;
  read_speed_mbs: number;
  integrity_passed: boolean;
  test_file_path: string;
  measurement: string;
  error: string | null;
}

export interface BiosStatus {
  name: string;
  console: string;
  found: boolean;
  hash_valid: boolean;
  expected_hash: string;
  actual_hash: string;
  catalog_version: string;
  catalog_source: string;
}

export interface SysmoduleStatus {
  title_id: string;
  name: string;
  author: string;
  description: string;
  enabled: boolean;
}

export interface ProgressEventPayload {
  progress?: number;
  message?: string;
}

export interface BackupPreview {
  file_count: number;
  uncompressed_bytes: number;
  roots: string[];
  conflict_policy: string;
}

export type SubTab = "logo" | "security" | "storage" | "emulation" | "rcm" | "sysmodules" | "backup" | "preflight";

export type PreflightSeverity = "pass" | "info" | "warn" | "fail";

export interface PreflightFinding {
  id: string;
  category: string;
  severity: PreflightSeverity;
  title: string;
  detail: string;
  fix: string | null;
}

export interface PreflightReport {
  root: string;
  read_only: boolean;
  state: "unreadable" | "virgin" | "non_switch_content" | "switch_setup";
  volume: {
    fs_type: string | null;
    total_bytes: number | null;
    free_bytes: number | null;
    cluster_bytes: number | null;
    simulated: boolean;
  };
  hekate_version: string | null;
  summary: { pass: number; info: number; warn: number; fail: number };
  findings: PreflightFinding[];
  next_steps: string[];
}
export type UtilityMessage = { text: string; type: "success" | "error" | "info" };
