// ./src/views/utilities/preflight.test.ts
/**
 * Verifies the preflight headline rules and size formatting independently of Tauri IPC.
 */

import { describe, expect, it } from "vitest";
import { formatBytes, preflightHeadline } from "./preflight";
import type { PreflightReport } from "./types";

const base: PreflightReport = {
  root: "/fake",
  read_only: true,
  state: "switch_setup",
  volume: { fs_type: "fat32", total_bytes: null, free_bytes: null, cluster_bytes: null, simulated: true },
  hekate_version: null,
  summary: { pass: 3, info: 1, warn: 0, fail: 0 },
  findings: [],
  next_steps: [],
};

describe("preflightHeadline", () => {
  it("reports failures before anything else", () => {
    const headline = preflightHeadline({ ...base, summary: { ...base.summary, fail: 2, warn: 5 } });
    expect(headline).toEqual({ tone: "error", text: "2 problems to fix before you rely on this card." });
  });

  it("recognises a blank card and a healthy card", () => {
    expect(preflightHeadline({ ...base, state: "virgin" }).tone).toBe("success");
    expect(preflightHeadline(base).text).toBe("Card looks healthy.");
  });

  it("flags warnings and unreadable targets", () => {
    expect(preflightHeadline({ ...base, summary: { ...base.summary, warn: 1 } }).text).toBe("1 item need attention.");
    expect(preflightHeadline({ ...base, state: "unreadable" }).tone).toBe("error");
  });
});

describe("formatBytes", () => {
  it("formats GiB, MiB and unknown values", () => {
    expect(formatBytes(32 * 1024 ** 3)).toBe("32.0 GiB");
    expect(formatBytes(400 * 1024 ** 2)).toBe("400 MiB");
    expect(formatBytes(null)).toBe("unknown");
  });
});
