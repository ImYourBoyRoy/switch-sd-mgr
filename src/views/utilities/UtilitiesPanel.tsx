// ./src/views/utilities/UtilitiesPanel.tsx
/**
 * Focused presentation component for the CFW utility panels.
 * It receives state and actions from useUtilities and performs no direct IPC.
 */

import type { ChangeEvent, DragEvent, RefObject } from "react";
import {
  AlertCircle,
  CheckCircle2,
  ClipboardCheck,
  ExternalLink,
  Flame,
  HardDrive,
  Image as ImageIcon,
  Info,
  Layers,
  Play,
  RefreshCw,
  Shield,
  ShieldAlert,
  ShieldCheck,
  Tv,
  XCircle,
} from "lucide-react";
import type {
  BenchmarkResult,
  BiosStatus,
  DnsStatus,
  PreflightReport,
  SubTab,
  SysmoduleStatus,
  UtilityMessage,
} from "./types";
import { formatBytes, preflightHeadline, severityLabels } from "./preflight";

interface UtilitiesPanelProps {
  activeSubTab: SubTab;
  onBack: () => void;
  message: UtilityMessage | null;
  imageLoaded: boolean;
  isInjectingLogo: boolean;
  canvasRef: RefObject<HTMLCanvasElement | null>;
  fileInputRef: RefObject<HTMLInputElement | null>;
  handleLogoDrop: (event: DragEvent<HTMLDivElement>) => void;
  handleLogoFileChange: (event: ChangeEvent<HTMLInputElement>) => void;
  handleInjectLogo: () => Promise<void>;
  securityLoading: boolean;
  dnsStatus: DnsStatus | null;
  runSecurityAudit: (silent?: boolean) => Promise<void>;
  benchLoading: boolean;
  benchResult: BenchmarkResult | null;
  runStorageBenchmark: () => Promise<void>;
  biosLoading: boolean;
  biosList: BiosStatus[];
  runBiosDoctor: (silent?: boolean) => Promise<void>;
  sysmodulesList: SysmoduleStatus[];
  sysmodulesLoading: boolean;
  loadSysmodules: (silent?: boolean) => Promise<void>;
  handleToggleSysmodule: (titleId: string, currentEnabled: boolean) => Promise<void>;
  backupLoading: boolean;
  backupProgress: number | null;
  handleCreateBackup: () => Promise<void>;
  handleRestoreBackup: () => Promise<void>;
  preflightLoading: boolean;
  preflightReport: PreflightReport | null;
  runPreflight: () => Promise<void>;
}

export function UtilitiesPanel({
  activeSubTab,
  onBack,
  message,
  imageLoaded,
  isInjectingLogo,
  canvasRef,
  fileInputRef,
  handleLogoDrop,
  handleLogoFileChange,
  handleInjectLogo,
  securityLoading,
  dnsStatus,
  runSecurityAudit,
  benchLoading,
  benchResult,
  runStorageBenchmark,
  biosLoading,
  biosList,
  runBiosDoctor,
  sysmodulesList,
  sysmodulesLoading,
  loadSysmodules,
  handleToggleSysmodule,
  backupLoading,
  backupProgress,
  handleCreateBackup,
  handleRestoreBackup,
  preflightLoading,
  preflightReport,
  runPreflight,
}: UtilitiesPanelProps) {
  return (    <div className="utility-panel-shell animate-fade-in">
      <div className="utility-back-bar">
        <button className="btn-secondary utility-back-btn flex-row items-center gap-2" onClick={onBack}>
          &larr; Back to Utilities Dashboard
        </button>
      </div>

      {/* Global message banner */}
      {message && (
        <div className={`notification elevated-card border-left-${message.type === "success" ? "success" : message.type === "error" ? "error" : "accent"} animate-slide-up`} style={{ marginBottom: "1rem" }}>
          <div className="notification-content flex-row items-center gap-2">
            {message.type === "success" ? (
              <CheckCircle2 size={18} className="text-success" />
            ) : message.type === "error" ? (
              <XCircle size={18} className="text-error" />
            ) : (
              <Info size={18} className="text-accent" />
            )}
            <span>{message.text}</span>
          </div>
        </div>
      )}

      <div className="glass-panel elevated-card p-6">
        {/* TAB 1: LOGO CUSTOMIZER */}
        {activeSubTab === "logo" && (
          <div className="flex-col gap-4">
            <div className="flex-row justify-between items-center border-bottom pb-4 mb-2">
              <div>
                <h3 className="text-lg font-bold flex-row items-center gap-2">
                  <ImageIcon size={20} className="text-accent" />
                  Bootlogo Customizer
                </h3>
                <p className="text-sm opacity-70">
                  Inject a custom startup image directly into Hekate's boot process.
                </p>
              </div>
            </div>

            <div className="logo-converter-layout flex-row gap-6">
              {/* Left Column: Drag & Drop Area */}
              <div className="flex-col flex-1 gap-4">
                <div
                  onDragOver={(e) => e.preventDefault()}
                  onDrop={handleLogoDrop}
                  onClick={() => fileInputRef.current?.click()}
                  onKeyDown={(event) => {
                    if (event.key === "Enter" || event.key === " ") {
                      event.preventDefault();
                      fileInputRef.current?.click();
                    }
                  }}
                  role="button"
                  tabIndex={0}
                  aria-label="Choose a bootlogo image"
                  className="drag-drop-zone elevated-card"
                  style={{ minHeight: "180px", cursor: "pointer", display: "flex", flexDirection: "column", alignItems: "center", justifyContent: "center", border: "2px dashed var(--border)", borderRadius: "18px", padding: "20px", background: "rgba(255,255,255,0.01)" }}
                >
                  <ImageIcon size={36} className="text-accent opacity-65 mb-2 animate-pulse" />
                  <strong>Drag & drop custom image</strong>
                  <span className="text-xs opacity-70">Supports PNG, JPG, WEBP, BMP</span>
                  <span className="text-xxs text-accent mt-2 font-mono">Will auto-crop to 720 x 1280 cover aspect</span>
                  <input
                    type="file"
                    ref={fileInputRef}
                    onChange={handleLogoFileChange}
                    accept="image/*"
                    className="hidden"
                  />
                </div>

                <div className="alert-box alert-info elevated-card mt-2" style={{ display: "flex", gap: "12px", background: "rgba(255,255,255,0.02)", border: "1px solid var(--border)", borderRadius: "12px", padding: "12px" }}>
                  <Info size={16} className="text-accent" style={{ flexShrink: 0, marginTop: "2px" }} />
                  <div className="alert-copy">
                    <strong>Formatting Details</strong>
                    <p className="text-xxs" style={{ margin: "4px 0 0 0", opacity: 0.8 }}>
                      The Switch screen's standard bootlogo demands uncompressed 32-bit ARGB/BGRA bitmaps sizing exactly 720 pixels wide by 1280 pixels tall. Our engine handles canvas downscaling, bottom-to-top flipping, and writes Hekate's <code>/bootloader/bootlogo.bmp</code> path securely.
                    </p>
                  </div>
                </div>

                <div className="flex-row gap-3 mt-2">
                  <button
                    onClick={handleInjectLogo}
                    disabled={!imageLoaded || isInjectingLogo}
                    className="btn btn-accent flex-row items-center justify-center gap-2 flex-1"
                    style={{ width: "100%", padding: "12px" }}
                  >
                    {isInjectingLogo ? (
                      <>
                        <RefreshCw size={16} className="animate-spin" />
                        <span>Injecting Bootlogo...</span>
                      </>
                    ) : (
                      <>
                        <Play size={16} />
                        <span>Apply Custom Bootlogo</span>
                      </>
                    )}
                  </button>
                </div>
              </div>

              {/* Right Column: Canvas Live Preview */}
              <div className="logo-preview-column flex-col items-center">
                <span className="text-xs font-semibold mb-2 opacity-85">720x1280 Target Preview</span>
                <div className="canvas-wrapper elevated-card" style={{ border: "4px solid #101114", borderRadius: "20px", overflow: "hidden", display: "flex", background: "#000" }}>
                  <canvas
                    ref={canvasRef}
                    className={`logo-canvas-preview ${imageLoaded ? "active" : ""}`}
                    style={{ width: "160px", height: "284px", display: imageLoaded ? "block" : "none" }}
                  />
                  {!imageLoaded && (
                    <div className="canvas-placeholder flex-col items-center justify-center" style={{ width: "160px", height: "284px", display: "flex", justifyContent: "center", alignItems: "center" }}>
                      <ImageIcon size={28} className="opacity-30 mb-1" />
                      <span className="text-xxs opacity-40">No Image Loaded</span>
                    </div>
                  )}
                </div>
              </div>
            </div>
          </div>
        )}

        {/* TAB 2: SECURITY SHIELD */}
        {activeSubTab === "security" && (
          <div className="flex-col gap-4">
            <div className="flex-row justify-between items-center border-bottom pb-4 mb-2">
              <div>
                <h3 className="text-lg font-bold flex-row items-center gap-2">
                  <Shield size={20} className="text-accent" />
                  90DNS & Telemetry Block Tester
                </h3>
                <p className="text-sm opacity-70">
                  Audit SD configuration cards and local PC networks to prevent Nintendo telemetry tracking.
                </p>
              </div>
              <button
                onClick={() => void runSecurityAudit()}
                disabled={securityLoading}
                className="btn btn-secondary flex-row items-center gap-2"
              >
                <RefreshCw size={16} className={securityLoading ? "animate-spin" : ""} />
                <span>Run Security Audit</span>
              </button>
            </div>

            {securityLoading ? (
              <div className="flex-col items-center justify-center py-12 gap-3">
                <RefreshCw size={32} className="text-accent animate-spin" />
                <span className="text-sm font-medium opacity-80">Auditing DNS blocks and hosts mappings...</span>
              </div>
            ) : dnsStatus ? (
              <div className="flex-col gap-4">
                {/* Overall Summary Banner */}
                <div className={`banner elevated-card flex-row gap-4 p-4 items-center ${
                  dnsStatus.static_default_blocked && dnsStatus.live_pc_blocked
                    ? "border-left-success bg-success-dim"
                    : "border-left-error bg-error-dim"
                }`} style={{
                  borderLeft: "4px solid",
                  borderColor: dnsStatus.static_default_blocked && dnsStatus.live_pc_blocked ? "#2ecc71" : "#e74c3c",
                  background: dnsStatus.static_default_blocked && dnsStatus.live_pc_blocked ? "rgba(46, 204, 113, 0.05)" : "rgba(231, 76, 60, 0.05)",
                  borderRadius: "12px",
                  display: "flex",
                  padding: "16px",
                  gap: "16px"
                }}>
                  {dnsStatus.static_default_blocked && dnsStatus.live_pc_blocked ? (
                    <>
                      <ShieldCheck size={28} className="text-success flex-shrink-0" />
                      <div>
                        <strong className="text-sm text-success" style={{ display: "block", fontSize: "0.95rem" }}>Configured and live block checks passed</strong>
                        <p className="text-xs opacity-85" style={{ margin: "4px 0 0 0" }}>
                          Both the SD hosts override and local DNS probe reported blocked. Review the individual statuses below for details.
                        </p>
                      </div>
                    </>
                  ) : (
                    <>
                      <ShieldAlert size={28} className="text-error flex-shrink-0" />
                      <div>
                        <strong className="text-sm text-error" style={{ display: "block", fontSize: "0.95rem" }}>Block checks need review</strong>
                        <p className="text-xs opacity-85" style={{ margin: "4px 0 0 0" }}>
                          Ensure your Switch is using emuMMC hosts blocking or configure 90DNS to avoid getting console banned.
                        </p>
                      </div>
                    </>
                  )}
                </div>

                {/* Shield Status Cards */}
                <div style={{ display: "grid", gridTemplateColumns: "repeat(auto-fit, minmax(240px, 1fr))", gap: "16px", marginTop: "8px" }}>
                  {/* Card 1: Default.txt */}
                  <div className="summary-card glass-panel elevated-card flex-col" style={{ padding: "16px", borderRadius: "16px" }}>
                    <div className="flex-row items-center justify-between" style={{ display: "flex", justifyContent: "space-between" }}>
                      <span className="text-xs opacity-75">Default hosts Configuration</span>
                      {dnsStatus.static_default_blocked ? (
                        <CheckCircle2 size={16} className="text-success" />
                      ) : (
                        <XCircle size={16} className="text-error" />
                      )}
                    </div>
                    <div className="metric-wrap mt-2">
                      <span className="text-sm font-bold">atmosphere/hosts/default.txt</span>
                    </div>
                    <span className={`text-xxs font-semibold mt-1 ${
                      dnsStatus.static_default_blocked ? "text-success" : "text-error"
                    }`} style={{ display: "block", fontSize: "0.76rem" }}>
                      {dnsStatus.static_default_status}
                    </span>
                  </div>

                  {/* Card 2: emummc.txt */}
                  <div className="summary-card glass-panel elevated-card flex-col" style={{ padding: "16px", borderRadius: "16px" }}>
                    <div className="flex-row items-center justify-between" style={{ display: "flex", justifyContent: "space-between" }}>
                      <span className="text-xs opacity-75">emuMMC hosts Configuration</span>
                      {dnsStatus.static_emummc_blocked ? (
                        <CheckCircle2 size={16} className="text-success" />
                      ) : (
                        <XCircle size={16} className="text-error" />
                      )}
                    </div>
                    <div className="metric-wrap mt-2">
                      <span className="text-sm font-bold">atmosphere/hosts/emummc.txt</span>
                    </div>
                    <span className={`text-xxs font-semibold mt-1 ${
                      dnsStatus.static_emummc_blocked ? "text-success" : "text-error"
                    }`} style={{ display: "block", fontSize: "0.76rem" }}>
                      {dnsStatus.static_emummc_status}
                    </span>
                  </div>

                  {/* Card 3: PC DNS Test */}
                  <div className="summary-card glass-panel elevated-card flex-col" style={{ padding: "16px", borderRadius: "16px" }}>
                    <div className="flex-row items-center justify-between" style={{ display: "flex", justifyContent: "space-between" }}>
                      <span className="text-xs opacity-75">Local PC network Resolution</span>
                      {dnsStatus.live_pc_blocked ? (
                        <CheckCircle2 size={16} className="text-success" />
                      ) : (
                        <XCircle size={16} className="text-warn" style={{ color: "#f1c40f" }} />
                      )}
                    </div>
                    <div className="metric-wrap mt-2">
                      <span className="text-sm font-bold">PC Live Telemetry resolving</span>
                    </div>
                    <span className={`text-xxs font-semibold mt-1 ${
                      dnsStatus.live_pc_blocked ? "text-success" : "text-warn"
                    }`} style={{ display: "block", fontSize: "0.76rem", color: dnsStatus.live_pc_blocked ? "#2ecc71" : "#f1c40f" }}>
                      {dnsStatus.live_pc_status}
                    </span>
                  </div>
                </div>

                <div className="alert-box alert-info elevated-card mt-2" style={{ display: "flex", gap: "12px", background: "rgba(255,255,255,0.02)", border: "1px solid var(--border)", borderRadius: "12px", padding: "12px" }}>
                  <Info size={16} className="text-accent" style={{ flexShrink: 0, marginTop: "2px" }} />
                  <div className="alert-copy">
                    <strong>Telemetry Shielding Guide</strong>
                    <p className="text-xs" style={{ margin: "4px 0 0 0", opacity: 0.8 }}>
                      Atmosphere CFW blocks telemetry tracking by creating overrides inside the <code>atmosphere/hosts/</code> folder. You can auto-generate a telemetry block list by going to the <strong>Config</strong> tab, choosing <strong>Create File</strong> on <code>default.txt</code>, and selecting the **Nintendo telemetry override** starter choice.
                    </p>
                  </div>
                </div>

                {/* Audited domains list */}
                <div className="glass-panel p-4 mt-2" style={{ border: "1px solid var(--border)", borderRadius: "16px", padding: "16px" }}>
                  <span className="text-xs font-semibold block mb-2 opacity-85" style={{ display: "block", marginBottom: "8px" }}>Nintendo Endpoints Checked:</span>
                  <div className="flex-col gap-1" style={{ display: "flex", flexDirection: "column", gap: "6px" }}>
                    {dnsStatus.checked_domains.map((domain) => (
                      <div key={domain} className="flex-row justify-between items-center text-xs border-bottom py-1 font-mono" style={{ display: "flex", justifyContent: "space-between", borderBottom: "1px solid rgba(255,255,255,0.03)", padding: "4px 0" }}>
                        <span>{domain}</span>
                        <span className="badge badge-accent" style={{ fontSize: "0.72rem" }}>127.0.0.1 / Sinkholed</span>
                      </div>
                    ))}
                  </div>
                </div>
              </div>
            ) : (
              <div className="flex-col items-center justify-center py-12 gap-3 opacity-60" style={{ display: "flex", flexDirection: "column", alignItems: "center", padding: "48px 0" }}>
                <Shield size={36} className="text-accent animate-pulse" />
                <span className="text-sm font-medium">Ready to perform network and hosts static audit.</span>
              </div>
            )}
          </div>
        )}

        {/* TAB 3: STORAGE BENCHMARK */}
        {activeSubTab === "storage" && (
          <div className="flex-col gap-4">
            <div className="flex-row justify-between items-center border-bottom pb-4 mb-2">
              <div>
                <h3 className="text-lg font-bold flex-row items-center gap-2">
                  <HardDrive size={20} className="text-accent" />
                  SD Card I/O Benchmark
                </h3>
                <p className="text-sm opacity-70">
                  Measure filesystem throughput and verify byte-for-byte read-back integrity.
                </p>
              </div>
              <button
                onClick={runStorageBenchmark}
                disabled={benchLoading}
                className="btn btn-accent flex-row items-center gap-2"
              >
                {benchLoading ? (
                  <>
                    <RefreshCw size={16} className="animate-spin" />
                    <span>Benchmarking...</span>
                  </>
                ) : (
                  <>
                    <Play size={16} />
                    <span>Start Storage Audit</span>
                  </>
                )}
              </button>
            </div>

            <div className="alert-box alert-warn elevated-card mt-2" style={{ display: "flex", gap: "12px", background: "rgba(241,196,15,0.02)", border: "1px solid rgba(241,196,15,0.2)", borderRadius: "12px", padding: "12px", color: "#f1c40f" }}>
              <AlertCircle size={16} className="text-warn" style={{ flexShrink: 0, marginTop: "2px" }} />
              <div className="alert-copy">
                <strong>Storage Audit Operation Notice</strong>
                <p className="text-xs" style={{ margin: "4px 0 0 0", color: "var(--text)", opacity: 0.8 }}>
                  This benchmark performs a fast 20MB filesystem write to <code>.sd_speedtest.tmp</code>, reads it back, verifies the bytes, and immediately deletes the test file. It measures the active filesystem path only; it cannot prove physical card authenticity.
                </p>
              </div>
            </div>

            {benchLoading ? (
              <div className="flex-col items-center justify-center py-12 gap-4" style={{ display: "flex", flexDirection: "column", alignItems: "center", padding: "48px 0", gap: "16px" }}>
                <RefreshCw size={36} className="text-accent animate-spin" />
                <div className="text-center">
                  <strong className="text-sm font-medium block" style={{ display: "block" }}>Writing mock diagnostic data...</strong>
                  <span className="text-xs opacity-70">Measuring write throughput, clearing caches, and checking byte integrity.</span>
                </div>
              </div>
            ) : benchResult ? (
              <div className="flex-col gap-4 mt-2">
                {/* Authenticity banner */}
                {benchResult.error ? (
                  <div className="banner border-left-error bg-error-dim flex-row gap-3 p-4 items-center" style={{ borderLeft: "4px solid #e74c3c", background: "rgba(231,76,60,0.05)", borderRadius: "12px", padding: "16px", display: "flex", gap: "12px" }}>
                    <ShieldAlert size={28} className="text-error" />
                    <div>
                      <strong className="text-sm text-error">Benchmark Failure</strong>
                      <p className="text-xs opacity-85" style={{ margin: "4px 0 0 0" }}>An error occurred: {benchResult.error}</p>
                    </div>
                  </div>
                ) : benchResult.integrity_passed ? (
                  <div className="banner border-left-success bg-success-dim flex-row gap-3 p-4 items-center" style={{ borderLeft: "4px solid #2ecc71", background: "rgba(46,204,113,0.05)", borderRadius: "12px", padding: "16px", display: "flex", gap: "12px" }}>
                    <ShieldCheck size={28} className="text-success" />
                    <div>
                      <strong className="text-sm text-success">Read-back integrity passed</strong>
                      <p className="text-xs opacity-85" style={{ margin: "4px 0 0 0" }}>
                        Data blocks match exactly on read-back. This confirms the tested filesystem round trip; it is not a physical authenticity certificate.
                      </p>
                    </div>
                  </div>
                ) : (
                  <div className="banner border-left-error bg-error-dim flex-row gap-3 p-4 items-center" style={{ borderLeft: "4px solid #e74c3c", background: "rgba(231,76,60,0.05)", borderRadius: "12px", padding: "16px", display: "flex", gap: "12px" }}>
                    <ShieldAlert size={28} className="text-error" />
                    <div>
                      <strong className="text-sm text-error">Read-back integrity failed</strong>
                      <p className="text-xs opacity-85" style={{ margin: "4px 0 0 0" }}>
                        A byte mismatch was detected during read-back. Stop using this target for important CFW data until the storage and connection are investigated.
                      </p>
                    </div>
                  </div>
                )}

                {/* Gauges/Cards metrics */}
                <div style={{ display: "grid", gridTemplateColumns: "1fr 1fr", gap: "16px" }}>
                  {/* Write speed metric */}
                  <div className="summary-card glass-panel elevated-card flex-col items-center justify-center p-6 gap-2" style={{ padding: "24px", display: "flex", flexDirection: "column", alignItems: "center", justifyContent: "center", borderRadius: "16px" }}>
                    <span className="text-xs opacity-75">Write Speed Thruput</span>
                    <div className="flex-row items-baseline gap-1 text-accent" style={{ display: "flex", alignItems: "baseline", gap: "4px" }}>
                      <span className="text-3xl font-extrabold font-mono" style={{ fontSize: "2rem" }}>
                        {benchResult.write_speed_mbs.toFixed(2)}
                      </span>
                      <span className="text-sm font-semibold">MB/s</span>
                    </div>
                    <span className="text-xxs opacity-70">Writing 20MB sequenced blocks</span>
                  </div>

                  {/* Read speed metric */}
                  <div className="summary-card glass-panel elevated-card flex-col items-center justify-center p-6 gap-2" style={{ padding: "24px", display: "flex", flexDirection: "column", alignItems: "center", justifyContent: "center", borderRadius: "16px" }}>
                    <span className="text-xs opacity-75">Read Speed Thruput</span>
                    <div className="flex-row items-baseline gap-1 text-accent" style={{ display: "flex", alignItems: "baseline", gap: "4px" }}>
                      <span className="text-3xl font-extrabold font-mono" style={{ fontSize: "2rem" }}>
                        {benchResult.read_speed_mbs.toFixed(2)}
                      </span>
                      <span className="text-sm font-semibold">MB/s</span>
                    </div>
                    <span className="text-xxs opacity-70">Reading 20MB sequenced blocks</span>
                  </div>
                </div>
                <p className="text-xs opacity-70">{benchResult.measurement}</p>

                {/* Drive Classification */}
                {!benchResult.error && (
                  <div className="glass-panel p-4 flex-row items-center gap-3" style={{ border: "1px solid var(--border)", borderRadius: "12px", display: "flex", padding: "16px", gap: "12px" }}>
                    <Flame size={20} className="text-accent" />
                    <div>
                    <strong className="text-xs block" style={{ display: "block", fontSize: "0.85rem" }}>Throughput reference (not certification)</strong>
                      <span className="text-xxs opacity-75" style={{ fontSize: "0.76rem" }}>
                        {benchResult.write_speed_mbs > 60.0
                          ? "Observed throughput is high for this test path. It does not certify a UHS rating or physical card authenticity."
                          : benchResult.write_speed_mbs > 25.0
                          ? "Observed throughput is in a standard range for this test path. It does not certify a U rating."
                          : "Observed throughput is low for this test path; check the reader, filesystem, and card before relying on it."
                        }
                      </span>
                    </div>
                  </div>
                )}
              </div>
            ) : (
              <div className="flex-col items-center justify-center py-12 gap-3 opacity-60" style={{ display: "flex", flexDirection: "column", alignItems: "center", padding: "48px 0" }}>
                <HardDrive size={36} className="text-accent animate-pulse" />
                <span className="text-sm font-medium">Ready to perform read/write diagnostic operations.</span>
              </div>
            )}
          </div>
        )}

        {/* TAB 4: EMULATION DOCTOR */}
        {activeSubTab === "emulation" && (
          <div className="flex-col gap-4">
            <div className="flex-row justify-between items-center border-bottom pb-4 mb-2">
              <div>
                <h3 className="text-lg font-bold flex-row items-center gap-2">
                  <Tv size={20} className="text-accent" />
                  Emulation BIOS doctor
                </h3>
                <p className="text-sm opacity-70">
                  Scan <code>/retroarch/cores/system/</code> against official MD5 databases to verify legitimate bios files.
                </p>
              </div>
              <button
                onClick={() => void runBiosDoctor()}
                disabled={biosLoading}
                className="btn btn-secondary flex-row items-center gap-2"
              >
                <RefreshCw size={16} className={biosLoading ? "animate-spin" : ""} />
                <span>Scan System Folders</span>
              </button>
            </div>

            {biosLoading ? (
              <div className="flex-col items-center justify-center py-12 gap-3">
                <RefreshCw size={32} className="text-accent animate-spin" />
                <span className="text-sm font-medium opacity-80">Scanning system directories and hashing files...</span>
              </div>
            ) : biosList.length > 0 ? (
              <div className="flex-col gap-4">
                {/* Statistics header */}
                <div className="flex-row justify-between items-center p-3 rounded-lg border" style={{ display: "flex", justifyContent: "space-between", background: "rgba(255,255,255,0.01)", padding: "12px", border: "1px solid var(--border)", borderRadius: "12px" }}>
                  <span className="text-xs font-semibold opacity-90">Scan results:</span>
                  <div className="flex-row gap-4 text-xs" style={{ display: "flex", gap: "16px" }}>
                    <span className="text-success flex-row items-center gap-1 font-semibold" style={{ display: "flex", alignItems: "center", gap: "4px", color: "#2ecc71" }}>
                      <CheckCircle2 size={14} />
                      {biosList.filter((b) => b.found && b.hash_valid).length} Verified
                    </span>
                    <span className="text-error flex-row items-center gap-1 font-semibold" style={{ display: "flex", alignItems: "center", gap: "4px", color: "#e74c3c" }}>
                      <AlertCircle size={14} />
                      {biosList.filter((b) => b.found && !b.hash_valid).length} Mismatched
                    </span>
                    <span className="text-muted flex-row items-center gap-1" style={{ display: "flex", alignItems: "center", gap: "4px", color: "var(--muted)" }}>
                      {biosList.filter((b) => !b.found).length} Missing
                    </span>
                  </div>
                </div>

                {/* BIOS Cards */}
                <div className="flex-col gap-3" style={{ display: "flex", flexDirection: "column", gap: "12px" }}>
                  {biosList.map((bios) => (
                    <div key={bios.name} className={`glass-panel elevated-card flex-col p-4`} style={{
                      padding: "16px",
                      borderRadius: "16px",
                      borderLeft: "4px solid",
                      borderColor: !bios.found ? "var(--muted)" : bios.hash_valid ? "#2ecc71" : "#e74c3c"
                    }}>
                      <div className="flex-row justify-between items-center" style={{ display: "flex", justifyContent: "space-between", alignItems: "center" }}>
                        <div className="flex-col">
                          <span className="text-xs opacity-65 font-mono" style={{ fontSize: "0.76rem" }}>{bios.console}</span>
                          <strong className="text-sm font-bold" style={{ fontSize: "0.95rem" }}>{bios.name}</strong>
                        </div>
                        <span className={`badge`} style={{
                          fontSize: "0.72rem",
                          padding: "4px 8px",
                          borderRadius: "6px",
                          background: !bios.found ? "rgba(255,255,255,0.05)" : bios.hash_valid ? "rgba(46,204,113,0.1)" : "rgba(231,76,60,0.1)",
                          color: !bios.found ? "var(--text)" : bios.hash_valid ? "#2ecc71" : "#e74c3c"
                        }}>
                          {!bios.found
                            ? "Missing File"
                            : bios.hash_valid
                            ? "Verified Legitimate"
                            : "Hash Mismatch"
                          }
                        </span>
                      </div>

                      <div className="mt-3 text-xxs font-mono opacity-70 flex-col gap-1 border-top pt-2" style={{ display: "flex", flexDirection: "column", gap: "4px", marginTop: "12px", borderTop: "1px solid rgba(255,255,255,0.03)", paddingTop: "8px" }}>
                        <div className="flex-row justify-between" style={{ display: "flex", justifyContent: "space-between" }}>
                          <span>Path:</span>
                          <span className="text-accent truncate">/retroarch/cores/system/{bios.name}</span>
                        </div>
                        <div className="flex-row justify-between" style={{ display: "flex", justifyContent: "space-between" }}>
                          <span>Expected MD5:</span>
                          <span>{bios.expected_hash}</span>
                        </div>
                        {bios.found && (
                          <div className="flex-row justify-between" style={{ display: "flex", justifyContent: "space-between" }}>
                            <span>Actual MD5:</span>
                            <span className={bios.hash_valid ? "text-success" : "text-error"} style={{ color: bios.hash_valid ? "#2ecc71" : "#e74c3c" }}>
                              {bios.actual_hash}
                            </span>
                          </div>
                        )}
                      </div>
                    </div>
                  ))}
                </div>

                  <div className="alert-box alert-info elevated-card mt-2" style={{ display: "flex", gap: "12px", background: "rgba(255,255,255,0.02)", border: "1px solid var(--border)", borderRadius: "12px", padding: "12px" }}>
                  <Info size={16} className="text-accent" style={{ flexShrink: 0, marginTop: "2px" }} />
                  <div className="alert-copy">
                    <strong>BIOS Directory Structuring</strong>
                    <p className="text-xs" style={{ margin: "4px 0 0 0", opacity: 0.8 }}>
                      RetroArch on the Switch requires exact filenames and casing inside <code>/retroarch/cores/system/</code> to support hardware mapping. Use this screen to check your own BIOS files; the bundled MD5 catalog is versioned and links to Libretro's current documentation.
                    </p>
                    {biosList[0] && (
                      <p className="text-xxs opacity-70">
                        Catalog {biosList[0].catalog_version}: <a href={biosList[0].catalog_source} target="_blank" rel="noopener noreferrer">Libretro BIOS documentation</a>. BIOS files are not bundled.
                      </p>
                    )}
                  </div>
                </div>
              </div>
            ) : (
              <div className="flex-col items-center justify-center py-12 gap-3 opacity-60" style={{ display: "flex", flexDirection: "column", alignItems: "center", padding: "48px 0" }}>
                <Tv size={36} className="text-accent animate-pulse" />
                <span className="text-sm font-medium">Ready to audit RetroArch system files.</span>
              </div>
            )}
          </div>
        )}

        {/* TAB 5: RCM INJECTOR GUIDE */}
        {activeSubTab === "rcm" && (
          <div className="flex-col gap-4">
            <div className="flex-row justify-between items-center border-bottom pb-4 mb-2">
              <div>
                <h3 className="text-lg font-bold flex-row items-center gap-2">
                  <Layers size={20} className="text-accent" />
                  Recovery (RCM) Payload Injection Guide
                </h3>
                <p className="text-sm opacity-70">
                  Learn how to trigger Recovery Mode (RCM) on your hardware and safely inject custom payloads.
                </p>
              </div>
            </div>

            <div className="rcm-guide-steps flex-col gap-4 mt-2" style={{ display: "flex", flexDirection: "column", gap: "16px" }}>
              {/* Step 1 */}
              <div className="flex-row gap-4 items-start" style={{ display: "flex", gap: "16px", alignItems: "flex-start" }}>
                <div className="step-number elevated-card" style={{ width: "28px", height: "28px", borderRadius: "50%", background: "var(--accent)", color: "#fff", display: "flex", alignItems: "center", justifyContent: "center", fontWeight: "bold", fontSize: "0.85rem", flexShrink: 0 }}>1</div>
                <div className="flex-col flex-1">
                  <strong className="text-sm font-semibold" style={{ fontSize: "0.95rem" }}>Power down Switch</strong>
                  <p className="text-xs opacity-75" style={{ margin: "4px 0 0 0" }}>
                    Hold down the physical power button on the top rail of the Switch for 5 seconds, choose **Power Options**, and select **Turn Off**. RCM cannot be triggered from standard sleep mode.
                  </p>
                </div>
              </div>

              {/* Step 2 */}
              <div className="flex-row gap-4 items-start" style={{ display: "flex", gap: "16px", alignItems: "flex-start" }}>
                <div className="step-number elevated-card" style={{ width: "28px", height: "28px", borderRadius: "50%", background: "var(--accent)", color: "#fff", display: "flex", alignItems: "center", justifyContent: "center", fontWeight: "bold", fontSize: "0.85rem", flexShrink: 0 }}>2</div>
                <div className="flex-col flex-1">
                  <strong className="text-sm font-semibold" style={{ fontSize: "0.95rem" }}>Insert Joy-Con RCM Jig</strong>
                  <p className="text-xs opacity-75" style={{ margin: "4px 0 0 0" }}>
                    Slide a purpose-built physical RCM jig fully down the **right-hand Joy-Con rail** until it reaches the bottom pins. Do not use paperclips, foil, or other improvised metal tools: they can short adjacent pins and permanently damage the console.
                  </p>
                </div>
              </div>

              {/* Step 3 */}
              <div className="flex-row gap-4 items-start" style={{ display: "flex", gap: "16px", alignItems: "flex-start" }}>
                <div className="step-number elevated-card" style={{ width: "28px", height: "28px", borderRadius: "50%", background: "var(--accent)", color: "#fff", display: "flex", alignItems: "center", justifyContent: "center", fontWeight: "bold", fontSize: "0.85rem", flexShrink: 0 }}>3</div>
                <div className="flex-col flex-1">
                  <strong className="text-sm font-semibold" style={{ fontSize: "0.95rem" }}>Boot into Recovery (RCM)</strong>
                  <p className="text-xs opacity-75" style={{ margin: "4px 0 0 0" }}>
                    Hold down the **Volume Up (+)** button on the top, and while holding it, click the **Power** button once. The screen must remain completely black (indicating it has booted in RCM, not standard Switch OS).
                  </p>
                </div>
              </div>

              {/* Step 4 */}
              <div className="flex-row gap-4 items-start" style={{ display: "flex", gap: "16px", alignItems: "flex-start" }}>
                <div className="step-number elevated-card" style={{ width: "28px", height: "28px", borderRadius: "50%", background: "var(--accent)", color: "#fff", display: "flex", alignItems: "center", justifyContent: "center", fontWeight: "bold", fontSize: "0.85rem", flexShrink: 0 }}>4</div>
                <div className="flex-col flex-1">
                  <strong className="text-sm font-semibold" style={{ fontSize: "0.95rem" }}>Connect to PC or Injector</strong>
                  <p className="text-xs opacity-75" style={{ margin: "4px 0 0 0" }}>
                    Connect the Switch to your PC using a reliable USB-C data cable. Alternatively, you can plug in a portable hardware payload injector (like an RCMLoader) or connect it to an Android phone using standard WebUSB OTG.
                  </p>
                </div>
              </div>

              {/* Step 5 */}
              <div className="flex-row gap-4 items-start" style={{ display: "flex", gap: "16px", alignItems: "flex-start" }}>
                <div className="step-number elevated-card" style={{ width: "28px", height: "28px", borderRadius: "50%", background: "var(--accent)", color: "#fff", display: "flex", alignItems: "center", justifyContent: "center", fontWeight: "bold", fontSize: "0.85rem", flexShrink: 0 }}>5</div>
                <div className="flex-col flex-1">
                  <strong className="text-sm font-semibold" style={{ fontSize: "0.95rem" }}>Inject Hekate / Payload.bin</strong>
                  <p className="text-xs opacity-75" style={{ margin: "4px 0 0 0" }}>
                    Launch your desktop payload launcher (such as TegraRCMGUI on Windows, fusee-launcher on macOS/Linux, or an online browser tool). Load the mirrored payload matching Hekate (e.g. <code>payload.bin</code>) to boot Atmosphere CFW.
                  </p>
                </div>
              </div>
            </div>

            {/* External links */}
            <div className="flex-row justify-end gap-3 mt-4 border-top pt-4" style={{ display: "flex", justifyContent: "flex-end", gap: "12px", borderTop: "1px solid var(--border)", paddingTop: "16px", marginTop: "16px" }}>
              <a
                href="https://webxusa.github.io/"
                target="_blank"
                rel="noopener noreferrer"
                className="btn btn-secondary flex-row items-center gap-2"
                style={{ display: "inline-flex", alignItems: "center", gap: "6px" }}
              >
                <span>WebUSB Injector Tool</span>
                <ExternalLink size={14} />
              </a>
              <a
                href="https://github.com/eliboa/TegraRcmGUI"
                target="_blank"
                rel="noopener noreferrer"
                className="btn btn-secondary flex-row items-center gap-2"
                style={{ display: "inline-flex", alignItems: "center", gap: "6px" }}
              >
                <span>Download TegraRcmGUI (PC)</span>
                <ExternalLink size={14} />
              </a>
            </div>
          </div>
        )}

        {/* TAB 6: BACKGROUND SYSMODULES */}
        {activeSubTab === "sysmodules" && (
          <div className="flex-col gap-4">
            <div className="flex-row justify-between items-center border-bottom pb-4 mb-2">
              <div>
                <h3 className="text-lg font-bold flex-row items-center gap-2">
                  <Flame size={20} className="text-accent" />
                  Background Sysmodules Manager
                </h3>
                <p className="text-sm opacity-70">
                  Inspect, toggle, and manage Atmosphere background system modules. Disabling unneeded modules saves RAM and increases game compatibility.
                </p>
              </div>
              <button
                className="btn-secondary flex-row items-center gap-2"
                onClick={() => loadSysmodules(false)}
                disabled={sysmodulesLoading}
              >
                <RefreshCw size={14} className={sysmodulesLoading ? "animate-spin" : ""} />
                Rescan Modules
              </button>
            </div>

            {sysmodulesLoading ? (
              <div className="loading-copy py-8">Auditing Atmosphere custom sysmodules...</div>
            ) : sysmodulesList.length === 0 ? (
              <div className="empty-state py-8 text-center text-muted">
                No custom system modules detected in <code>/atmosphere/contents/</code>.
              </div>
            ) : (
              <div className="sysmodules-grid mt-2">
                {sysmodulesList.map((mod) => (
                  <article key={mod.title_id} className="sysmodule-card elevated-card">
                    <div className="sysmodule-header">
                      <div>
                        <h4>{mod.name}</h4>
                        <small className="sysmodule-author">by {mod.author}</small>
                      </div>
                      <label className="toggle-switch" aria-label={`Toggle ${mod.name} auto-boot`}>
                        <input
                          type="checkbox"
                          checked={mod.enabled}
                          onChange={() => handleToggleSysmodule(mod.title_id, mod.enabled)}
                        />
                        <span className="toggle-slider"></span>
                      </label>
                    </div>
                    <p className="sysmodule-description text-xs mt-2 opacity-85">{mod.description}</p>
                    <div className="sysmodule-footer mt-3">
                      <span className="font-mono text-xxs opacity-60">ID: {mod.title_id}</span>
                      <span className={`status-pill ${mod.enabled ? "up_to_date" : "not_installed"}`}>
                        {mod.enabled ? "Auto-boot Active" : "Disabled"}
                      </span>
                    </div>
                  </article>
                ))}
              </div>
            )}
          </div>
        )}

        {/* TAB 7: CORE BACKUP & RESTORE */}
        {activeSubTab === "preflight" && (
          <div className="flex-col gap-4">
            <div className="flex-row justify-between items-center border-bottom pb-4 mb-2">
              <div>
                <h3 className="text-lg font-bold flex-row items-center gap-2">
                  <ClipboardCheck size={20} className="text-accent" />
                  SD Preflight
                </h3>
                <p className="text-sm opacity-70">
                  A read-only check of the SD target. It never writes to the card.
                </p>
              </div>
              <button
                onClick={() => void runPreflight()}
                disabled={preflightLoading}
                className="btn btn-accent flex-row items-center gap-2"
              >
                <RefreshCw size={16} className={preflightLoading ? "animate-spin" : ""} />
                <span>{preflightLoading ? "Scanning..." : "Scan again"}</span>
              </button>
            </div>

            {preflightReport && (
              <>
                <div className="flex-col gap-1">
                  <strong className={`text-${preflightHeadline(preflightReport).tone === "success" ? "success" : preflightHeadline(preflightReport).tone === "warn" ? "warn" : "error"}`}>
                    {preflightHeadline(preflightReport).text}
                  </strong>
                  <span className="text-xs opacity-70 font-mono">{preflightReport.root}</span>
                  <span className="text-xs opacity-70">
                    {preflightReport.volume.fs_type ?? "filesystem unknown"} &middot; {formatBytes(preflightReport.volume.free_bytes)} free of {formatBytes(preflightReport.volume.total_bytes)}
                    {preflightReport.hekate_version ? ` · Hekate ${preflightReport.hekate_version}` : ""}
                    {preflightReport.volume.simulated ? " · simulated test disk" : ""}
                  </span>
                  <span className="text-xs opacity-70">
                    {preflightReport.summary.fail} problems, {preflightReport.summary.warn} to review, {preflightReport.summary.pass} passed
                  </span>
                </div>

                <ul className="flex-col gap-2">
                  {preflightReport.findings.map((finding) => (
                    <li key={finding.id} className="flex-row gap-3 items-center elevated-card p-3">
                      {finding.severity === "pass" ? (
                        <CheckCircle2 size={18} className="text-success" />
                      ) : finding.severity === "fail" ? (
                        <XCircle size={18} className="text-error" />
                      ) : finding.severity === "warn" ? (
                        <AlertCircle size={18} className="text-warn" />
                      ) : (
                        <Info size={18} className="text-accent" />
                      )}
                      <div className="flex-col gap-1">
                        <strong className="text-sm">
                          {finding.title} <span className="text-xs opacity-60">({severityLabels[finding.severity]})</span>
                        </strong>
                        {finding.detail && <span className="text-xs opacity-80">{finding.detail}</span>}
                        {finding.fix && <span className="text-xs text-accent">Fix: {finding.fix}</span>}
                      </div>
                    </li>
                  ))}
                </ul>

                {preflightReport.next_steps.length > 0 && (
                  <div className="flex-col gap-2">
                    <strong className="text-sm">
                      {preflightReport.state === "virgin" || preflightReport.state === "non_switch_content" ? "Set-up checklist" : "What to do next"}
                    </strong>
                    <ol className="flex-col gap-1 text-xs opacity-85">
                      {preflightReport.next_steps.map((step) => (
                        <li key={step}>{step}</li>
                      ))}
                    </ol>
                  </div>
                )}
              </>
            )}
          </div>
        )}

        {activeSubTab === "backup" && (
          <div className="flex-col gap-4">
            <div className="flex-row justify-between items-center border-bottom pb-4 mb-2">
              <div>
                <h3 className="text-lg font-bold flex-row items-center gap-2">
                  <HardDrive size={20} className="text-accent" />
                  SD Backup & Recovery Suite
                </h3>
                <p className="text-sm opacity-70">
                  Secure your custom firmware environment by creating compressed zip archives of core system folders.
                </p>
              </div>
            </div>

            <div className="backup-actions-grid mt-2">
              <article className="backup-action-card elevated-card p-4">
                <h4>Create Core Backup</h4>
                <p className="text-xs opacity-75 mt-1">
                  Zips <code>atmosphere</code>, <code>bootloader</code>, <code>switch</code>, and <code>retroarch</code> directories. Excludes heavy game installs (Nintendo folder) for rapid, space-saving archiving.
                </p>
                <button
                  className="btn-primary mt-4 w-full"
                  disabled={backupLoading}
                  onClick={handleCreateBackup}
                >
                  Create Backup Archive (.zip)
                </button>
              </article>

              <article className="backup-action-card elevated-card p-4">
                <h4>Restore Core Workspace</h4>
                <p className="text-xs opacity-75 mt-1">
                  Restores custom firmware and settings by extracting a previously created backup ZIP. Existing folders are automatically backed up as `.bak` during restoration.
                </p>
                <button
                  className="btn-secondary mt-4 w-full"
                  disabled={backupLoading}
                  onClick={handleRestoreBackup}
                >
                  Restore SD card from ZIP
                </button>
              </article>
            </div>

            {backupLoading && (
              <div className="backup-progress-container mt-4 elevated-card p-4 flex-col gap-2">
                <strong className="text-sm">Processing SD Archive Operations...</strong>
                {backupProgress !== null && (
                  <>
                    <div className="progress-bar-bg w-full" style={{ height: "8px", borderRadius: "4px", background: "rgba(255,255,255,0.05)", overflow: "hidden" }}>
                      <div
                        className="progress-bar-fill"
                        style={{
                          height: "100%",
                          width: `${backupProgress}%`,
                          background: "var(--accent)",
                          transition: "width 0.2s ease-out",
                        }}
                      ></div>
                    </div>
                    <small className="opacity-75">{backupProgress}% Complete</small>
                  </>
                )}
              </div>
            )}
          </div>
        )}
      </div>
    </div>  );
}
