// ./src/views/FirmwareView.tsx
/**
 * Firmware catalog, compatibility checks, download controls, and Daybreak
 * guidance for the active Switch SD target. Downloads are validated again by
 * the Rust backend before any firmware file is written.
 */
import { useState, useEffect } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  Download,
  AlertTriangle,
  CheckCircle,
  Cpu,
  BookOpen,
  Info,
  ChevronRight,
  ShieldAlert
} from "lucide-react";
import { PageHeader } from "../components/ui";
import type { SourceRecord } from "../app-types";

interface ProgressPayload {
  stage: string;
  message: string;
  source_id: string | null;
  current: number | null;
  total: number | null;
}

interface FirmwareVersion {
  version: string;
  url: string;
  minAtmosphere?: string;
  minHekate?: string;
  releaseDate: string;
  description: string;
}

interface GithubReleaseAsset {
  name: string;
  browser_download_url: string;
}

interface GithubRelease {
  tag_name: string;
  published_at?: string | null;
  body?: string | null;
  draft?: boolean;
  prerelease?: boolean;
  assets?: GithubReleaseAsset[];
}

function isGithubRelease(value: unknown): value is GithubRelease {
  if (!value || typeof value !== "object") return false;
  const release = value as Partial<GithubRelease>;
  return (
    typeof release.tag_name === "string" &&
    (release.published_at === undefined || release.published_at === null || typeof release.published_at === "string") &&
    (release.body === undefined || release.body === null || typeof release.body === "string") &&
    (release.draft === undefined || typeof release.draft === "boolean") &&
    (release.prerelease === undefined || typeof release.prerelease === "boolean") &&
    (!release.assets || (Array.isArray(release.assets) && release.assets.every(
      (asset) => asset && typeof asset.name === "string" && typeof asset.browser_download_url === "string",
    )))
  );
}

const DEFAULT_FIRMWARES: FirmwareVersion[] = [
  {
    version: "22.5.0",
    url: "https://archive.org/download/nintendo-switch-global-firmwares/Firmware%2022.5.0.zip",
    releaseDate: "2026-06-16",
    description: "Community catalog fallback entry. Review current Atmosphere, Hekate, and Daybreak notes before installation."
  },
  {
    version: "22.1.0",
    url: "https://archive.org/download/nintendo-switch-global-firmwares/Firmware%2022.1.0.zip",
    releaseDate: "2026-04-06",
    description: "Community catalog fallback entry. Review current Atmosphere, Hekate, and Daybreak notes before installation."
  },
  {
    version: "22.0.0",
    url: "https://archive.org/download/nintendo-switch-global-firmwares/Firmware%2022.0.0.zip",
    releaseDate: "2026-03-09",
    description: "Community catalog fallback entry. Review current Atmosphere, Hekate, and Daybreak notes before installation."
  },
  {
    version: "21.0.0",
    url: "https://archive.org/download/nintendo-switch-global-firmwares/Firmware%2021.0.0.zip",
    releaseDate: "2025-10-14",
    description: "Community catalog fallback entry. Review current Atmosphere, Hekate, and Daybreak notes before installation."
  },
  {
    version: "20.0.0",
    url: "https://archive.org/download/nintendo-switch-global-firmwares/Firmware%2020.0.0.zip",
    releaseDate: "2025-04-30",
    description: "Community catalog fallback entry. Review current Atmosphere, Hekate, and Daybreak notes before installation."
  },
  {
    version: "19.0.1",
    url: "https://archive.org/download/nintendo-switch-global-firmwares/Firmware%2019.0.1.zip",
    releaseDate: "2024-10-22",
    description: "Community catalog fallback entry. Review current Atmosphere, Hekate, and Daybreak notes before installation."
  },
  {
    version: "18.1.0",
    url: "https://archive.org/download/nintendo-switch-global-firmwares/Firmware%2018.1.0.zip",
    releaseDate: "2024-06-10",
    description: "Community catalog fallback entry. Review current Atmosphere, Hekate, and Daybreak notes before installation."
  }
];

function parseFirmwareVersion(raw: string): [number, number, number] | null {
  const match = /^v?(\d+)\.(\d+)\.(\d+)$/.exec(raw.trim());
  if (!match) return null;
  return [Number(match[1]), Number(match[2]), Number(match[3])];
}

function compareFirmwareVersions(left: string, right: string): number {
  const leftParts = parseFirmwareVersion(left);
  const rightParts = parseFirmwareVersion(right);
  if (!leftParts || !rightParts) return left.localeCompare(right);
  for (let index = 0; index < leftParts.length; index += 1) {
    if (leftParts[index] !== rightParts[index]) {
      return leftParts[index] - rightParts[index];
    }
  }
  return 0;
}

function isSafeGithubRepo(repo: string): boolean {
  return /^[A-Za-z0-9_.-]+\/[A-Za-z0-9_.-]+$/.test(repo.trim());
}

interface FirmwareViewProps {
  openSettings: () => void;
  openUpdates: () => void;
  sdRoot: string;
  allSources: SourceRecord[];
}

export function FirmwareView({ openSettings, openUpdates, sdRoot, allSources }: FirmwareViewProps) {
  const [atmosphereVersion, setAtmosphereVersion] = useState<string | null>(null);
  const [hekateVersion, setHekateVersion] = useState<string | null>(null);
  const [firmwares, setFirmwares] = useState<FirmwareVersion[]>(DEFAULT_FIRMWARES);
  const [selectedFirmware, setSelectedFirmware] = useState<FirmwareVersion>(DEFAULT_FIRMWARES[0]);
  const [useCustomUrl, setUseCustomUrl] = useState(false);

  useEffect(() => {
    const controller = new AbortController();
    const fetchLatestMetadata = async () => {
      // Find the repository from sources if configured, fallback to THZoria/NX_Firmware
      const firmwareSource = allSources.find(s => s.id === "firmware");
      const repo = firmwareSource?.source?.repo || "THZoria/NX_Firmware";
      if (!isSafeGithubRepo(repo)) return;

      try {
        const response = await fetch(`https://api.github.com/repos/${repo}/releases?per_page=100`, {
          signal: controller.signal,
          headers: { Accept: "application/vnd.github+json" },
        });
        if (response.ok) {
          const releases = await response.json() as unknown;
          const parsed = (Array.isArray(releases) ? releases : [])
            .filter(isGithubRelease)
            .filter((release) => !release.draft)
            .filter((release) => !release.prerelease)
            .map((rel) => {
            const asset = rel.assets?.find((candidate) => candidate.name.toLowerCase().endsWith(".zip"));
            const releaseDate = rel.published_at ? rel.published_at.substring(0, 10) : "";
            const parts = parseFirmwareVersion(rel.tag_name);
            if (!parts) return null;
            const version = parts.join(".");
            const description = rel.body
              ? rel.body.replace(/\s+/g, " ").trim().slice(0, 160)
              : `Nintendo Switch system firmware package ${version}.`;

            return {
              version,
              url: asset?.browser_download_url || "",
              releaseDate,
              description: description.length === 160 ? `${description}...` : description,
            };
          }).filter((firmware): firmware is FirmwareVersion => Boolean(firmware?.url));

          const unique = Array.from(new Map(parsed.map((firmware) => [firmware.version, firmware])).values())
            .sort((left, right) => compareFirmwareVersions(right.version, left.version));

          if (unique.length > 0) {
            setFirmwares(unique);
            setSelectedFirmware(unique[0]);
          }
        }
      } catch (error) {
        if (error instanceof DOMException && error.name === "AbortError") return;
        // Fall back silently to default offline catalog if offline
      }
    };
    void fetchLatestMetadata();
    return () => controller.abort();
  }, [allSources]);

  const [customUrl, setCustomUrl] = useState("");
  const [isDownloading, setIsDownloading] = useState(false);
  const [downloadProgress, setDownloadProgress] = useState<string>("");
  const [downloadStage, setDownloadStage] = useState<string>("");
  const [downloadSuccess, setDownloadSuccess] = useState<string | null>(null);
  const [downloadError, setDownloadError] = useState<string | null>(null);
  const [completedSteps, setCompletedSteps] = useState<Record<number, boolean>>({});

  const checkAtmosphere = async () => {
    try {
      const version = await invoke<string | null>("cmd_get_atmosphere_version");
      setAtmosphereVersion(version);
    } catch {
      setAtmosphereVersion(null);
    }
  };

  const checkHekate = async () => {
    try {
      const version = await invoke<string | null>("cmd_get_hekate_version");
      setHekateVersion(version);
    } catch {
      setHekateVersion(null);
    }
  };

  useEffect(() => {
    void checkAtmosphere();
    void checkHekate();
  }, [sdRoot]);

  useEffect(() => {
    let unlisten: (() => void) | undefined;

    if (isDownloading) {
      listen<ProgressPayload>("sd-updater://progress", (event) => {
        if (event.payload.stage === "firmware") {
          setDownloadStage(event.payload.stage);
          setDownloadProgress(event.payload.message);
        }
      }).then((fn) => {
        unlisten = fn;
      });
    }

    return () => {
      unlisten?.();
    };
  }, [isDownloading]);

  // Dynamic compatibility helpers
  const getAtmosphereCompatibility = () => {
    if (!atmosphereVersion) return { status: "unknown", message: "No active Atmosphere custom firmware detected." };
    if (!selectedFirmware.minAtmosphere) {
      return { status: "warning", message: "No verified Atmosphere minimum is published for this catalog entry; review the current Atmosphere release notes before proceeding." };
    }
    if (atmosphereVersion === "detected") return { status: "warning", message: "Atmosphere detected (version untracked). Review the current Atmosphere release notes before proceeding." };

    const cleanAts = atmosphereVersion.replace(/^v/, "");
    const cleanMin = selectedFirmware.minAtmosphere;

    const atsParts = cleanAts.split(".").map(Number);
    const minParts = cleanMin.split(".").map(Number);

    for (let i = 0; i < 3; i++) {
      const a = atsParts[i] || 0;
      const m = minParts[i] || 0;
      if (a > m) return { status: "safe", message: `Compatible! Active Atmosphere (${atmosphereVersion}) is safe.` };
      if (a < m) return { status: "unsafe", message: `Incompatible! Atmosphere ${atmosphereVersion} is outdated (requires v${selectedFirmware.minAtmosphere}+).` };
    }
    return { status: "safe", message: `Compatible! Active Atmosphere (${atmosphereVersion}) is safe.` };
  };

  const getHekateCompatibility = () => {
    if (!hekateVersion) return { status: "unknown", message: "No active Hekate bootloader detected." };
    if (!selectedFirmware.minHekate) {
      return { status: "warning", message: "No verified Hekate minimum is published for this catalog entry; review the current Hekate release notes before proceeding." };
    }
    if (hekateVersion === "detected") return { status: "warning", message: "Hekate detected (version untracked). Review the current Hekate release notes before proceeding." };

    const cleanHek = hekateVersion.replace(/^v/, "");
    const cleanMin = selectedFirmware.minHekate;

    const hekParts = cleanHek.split(".").map(Number);
    const minParts = cleanMin.split(".").map(Number);

    for (let i = 0; i < 3; i++) {
      const h = hekParts[i] || 0;
      const m = minParts[i] || 0;
      if (h > m) return { status: "safe", message: `Compatible! Active Hekate (${hekateVersion}) is safe.` };
      if (h < m) return { status: "unsafe", message: `Incompatible! Hekate ${hekateVersion} is outdated (requires v${selectedFirmware.minHekate}+).` };
    }
    return { status: "safe", message: `Compatible! Active Hekate (${hekateVersion}) is safe.` };
  };

  const atsCompat = getAtmosphereCompatibility();
  const hekCompat = getHekateCompatibility();

  const isSafe = atsCompat.status === "safe" && hekCompat.status === "safe";
  const isUnsafe = atsCompat.status === "unsafe" || hekCompat.status === "unsafe";
  const isWarning = !isUnsafe && (atsCompat.status === "warning" || hekCompat.status === "warning");

  const handleDownload = async () => {
    setIsDownloading(true);
    setDownloadSuccess(null);
    setDownloadError(null);
    setDownloadProgress("Preparing download target...");

    const urlToUse = useCustomUrl ? customUrl.trim() : selectedFirmware.url;
    if (!urlToUse) {
      setDownloadError("Please provide a valid download URL.");
      setIsDownloading(false);
      return;
    }

    try {
      const result = await invoke<string>("cmd_download_firmware", {
        version: selectedFirmware.version,
        url: urlToUse
      });
      setDownloadSuccess(result);
      setCompletedSteps({}); // Reset steps helper
      void checkAtmosphere(); // Refresh Atmosphere status
      void checkHekate(); // Refresh Hekate status
    } catch (err) {
      setDownloadError(String(err));
    } finally {
      setIsDownloading(false);
    }
  };

  const toggleStep = (stepIndex: number) => {
    setCompletedSteps((prev) => ({
      ...prev,
      [stepIndex]: !prev[stepIndex]
    }));
  };

  const installationSteps = [
    {
      title: "Confirm target /firmware folder",
      desc: `Check that all downloaded files exist on your SD target under '/firmware/'. The downloader flat-extracted them for Daybreak.`
    },
    {
      title: "Insert SD card and boot Switch",
      desc: "Safely eject the SD card, plug it into your Nintendo Switch, and boot the console into Atmosphere Custom Firmware."
    },
    {
      title: "Temporarily disable Switch themes",
      desc: "If you have custom console themes active, temporarily disable them now to prevent system crashes after the firmware update."
    },
    {
      title: "Launch Daybreak homebrew utility",
      desc: "Open the Album/HBMenu on your Switch and launch 'Daybreak' (Atmosphere's official, verified offline updater)."
    },
    {
      title: "Select firmware directory & check",
      desc: "Choose 'Install', select the '/firmware' directory, and wait for Daybreak to validate the system update files."
    },
    {
      title: "Perform installation (FAT32 + exFAT)",
      desc: "Select 'Preserve Settings' and then select 'Install (FAT32 + exFAT)'. Follow the prompts and click 'Reboot' to finish!"
    }
  ];

  return (
    <section className="view fade-in">
      <PageHeader
        title="Firmware Downloader"
        subtitle="Download firmware packages for offline installation via Daybreak. The console and Daybreak remain the final compatibility checks."
      />

      <div className="panel-grid dashboard-grid">
        {/* Mirror & Selection Panel */}
        <section className="panel elevated-card">
          <div className="panel-header">
            <div>
              <h3>1. Select Firmware Version</h3>
              <small>Choose a trusted firmware release or configure a custom download mirror.</small>
            </div>
          </div>

          <div style={{ display: "flex", flexDirection: "column", gap: "1rem", marginTop: "1rem" }}>
            <div className="settings-field">
              <label htmlFor="firmware-version">Target Firmware Version</label>
              <select
                id="firmware-version"
                value={useCustomUrl ? "custom" : selectedFirmware.version}
                onChange={(e) => {
                  if (e.target.value === "custom") {
                    setUseCustomUrl(true);
                  } else {
                    setUseCustomUrl(false);
                    const selected = firmwares.find(f => f.version === e.target.value);
                    if (selected) setSelectedFirmware(selected);
                  }
                }}
                disabled={isDownloading}
                className="input-field"
                style={{ width: "100%" }}
              >
                {firmwares.map((f) => (
                  <option key={f.version} value={f.version}>
                    Firmware {f.version} ({f.releaseDate})
                  </option>
                ))}
                <option value="custom">Custom Mirror ZIP URL...</option>
              </select>
            </div>

            {useCustomUrl && (
              <div className="settings-field fade-in" style={{ marginTop: "0.25rem" }}>
                <label htmlFor="firmware-custom-url">Direct ZIP Download URL</label>
                <input
                  id="firmware-custom-url"
                  type="text"
                  placeholder="https://example.com/firmware.zip"
                  value={customUrl}
                  onChange={(e) => setCustomUrl(e.target.value)}
                  disabled={isDownloading}
                  className="input-field"
                  style={{ width: "100%" }}
                />
                <small className="help-text">Must point to a direct download link of a flat zip file containing official firmware files.</small>
              </div>
            )}

            <div className="info-alert" style={{ background: "rgba(255, 255, 255, 0.03)", padding: "1rem", borderRadius: "8px", border: "1px solid rgba(255, 255, 255, 0.05)" }}>
              <div style={{ display: "flex", gap: "0.75rem", alignItems: "flex-start" }}>
                <Info size={20} className="theme-color" style={{ marginTop: "2px", flexShrink: 0 }} />
                <div>
                  <h5 style={{ margin: 0, fontWeight: 600 }}>Release details</h5>
                  <p style={{ margin: "0.25rem 0 0", opacity: 0.8, fontSize: "0.85rem" }}>
                    {selectedFirmware.description}
                  </p>
                </div>
              </div>
            </div>
          </div>
        </section>

        {/* Safety Guard Panel */}
        <section className="panel elevated-card">
          <div className="panel-header" style={{ display: "flex", justifyContent: "space-between", alignItems: "center" }}>
            <div>
              <h3>2. Environment Safety Guard</h3>
              <small>Validates compatibility with installed custom firmware and bootloaders.</small>
            </div>
            <div style={{ flexShrink: 0, display: "flex", alignItems: "center", justifyContent: "center" }}>
              {isSafe && <CheckCircle size={22} style={{ color: "#2ecc71" }} />}
              {isUnsafe && <ShieldAlert size={22} style={{ color: "#e74c3c" }} />}
              {isWarning && <AlertTriangle size={22} style={{ color: "#f1c40f" }} />}
            </div>
          </div>

          <div style={{ display: "flex", flexDirection: "column", gap: "1.2rem", marginTop: "1.25rem" }}>
            {/* Atmosphere Row */}
            <div style={{ display: "flex", flexDirection: "column", gap: "0.5rem" }}>
              <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", padding: "0.75rem 1rem", background: "rgba(255, 255, 255, 0.02)", borderRadius: "12px", border: "1px solid rgba(255, 255, 255, 0.04)" }}>
                <div style={{ display: "flex", gap: "0.75rem", alignItems: "center" }}>
                  <Cpu size={18} className="theme-color" />
                  <span style={{ fontWeight: 500, fontSize: "0.9rem" }}>Active Atmosphere:</span>
                </div>
                <strong style={{ fontSize: "0.95rem" }} className={atsCompat.status === "unsafe" ? "error-color" : "theme-color"}>
                  {atmosphereVersion === "detected" ? "Folder Detected" : (atmosphereVersion || "Not Installed / Missing")}
                </strong>
              </div>

              <div className={`compat-status-banner ${atsCompat.status}`} style={{
                padding: "8px 12px",
                borderRadius: "8px",
                fontSize: "0.82rem",
                display: "flex",
                alignItems: "center",
                gap: "8px",
                background: atsCompat.status === "safe" ? "rgba(46, 204, 113, 0.06)" : atsCompat.status === "unsafe" ? "rgba(231, 76, 60, 0.06)" : "rgba(241, 196, 15, 0.06)",
                border: "1px solid",
                borderColor: atsCompat.status === "safe" ? "rgba(46, 204, 113, 0.2)" : atsCompat.status === "unsafe" ? "rgba(231, 76, 60, 0.2)" : "rgba(241, 196, 15, 0.2)",
                color: atsCompat.status === "safe" ? "#2ecc71" : atsCompat.status === "unsafe" ? "#e74c3c" : "#f1c40f"
              }}>
                {atsCompat.status === "safe" ? <CheckCircle size={14} /> : <ShieldAlert size={14} />}
                <span>{atsCompat.message}</span>
              </div>
            </div>

            {/* Hekate Row */}
            <div style={{ display: "flex", flexDirection: "column", gap: "0.5rem" }}>
              <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", padding: "0.75rem 1rem", background: "rgba(255, 255, 255, 0.02)", borderRadius: "12px", border: "1px solid rgba(255, 255, 255, 0.04)" }}>
                <div style={{ display: "flex", gap: "0.75rem", alignItems: "center" }}>
                  <Cpu size={18} className="theme-color" />
                  <span style={{ fontWeight: 500, fontSize: "0.9rem" }}>Active Hekate:</span>
                </div>
                <strong style={{ fontSize: "0.95rem" }} className={hekCompat.status === "unsafe" ? "error-color" : "theme-color"}>
                  {hekateVersion === "detected" ? "update.bin Detected" : (hekateVersion || "Not Installed / Missing")}
                </strong>
              </div>

              <div className={`compat-status-banner ${hekCompat.status}`} style={{
                padding: "8px 12px",
                borderRadius: "8px",
                fontSize: "0.82rem",
                display: "flex",
                alignItems: "center",
                gap: "8px",
                background: hekCompat.status === "safe" ? "rgba(46, 204, 113, 0.06)" : hekCompat.status === "unsafe" ? "rgba(231, 76, 60, 0.06)" : "rgba(241, 196, 15, 0.06)",
                border: "1px solid",
                borderColor: hekCompat.status === "safe" ? "rgba(46, 204, 113, 0.2)" : hekCompat.status === "unsafe" ? "rgba(231, 76, 60, 0.2)" : "rgba(241, 196, 15, 0.2)",
                color: hekCompat.status === "safe" ? "#2ecc71" : hekCompat.status === "unsafe" ? "#e74c3c" : "#f1c40f"
              }}>
                {hekCompat.status === "safe" ? <CheckCircle size={14} /> : <ShieldAlert size={14} />}
                <span>{hekCompat.message}</span>
              </div>
            </div>

            {/* Action Box */}
            <div style={{ display: "flex", flexDirection: "column", gap: "0.75rem", marginTop: "0.5rem" }}>
              {isUnsafe && (
                <button
                  className="btn-secondary"
                  onClick={openUpdates}
                  style={{ width: "100%", justifyContent: "center" }}
                >
                  Go to Updates Tab
                </button>
              )}
              <button
                className="btn-primary"
                onClick={handleDownload}
                disabled={isDownloading || (isUnsafe && !useCustomUrl)}
                style={{ width: "100%", justifyContent: "center" }}
              >
                <Download size={18} />
                Download Firmware {selectedFirmware.version}
              </button>

              <div className="settings-field" style={{ margin: 0 }}>
                <small className="help-text">
                  Downloads directly and extracts cleanly to <code style={{ color: "var(--theme-color-primary)" }}>{sdRoot ? `${sdRoot}/firmware/` : "SD/firmware/"}</code>.{" "}
                  <button
                    onClick={openSettings}
                    style={{ background: "none", border: "none", padding: 0, color: "var(--theme-color-primary)", textDecoration: "underline", cursor: "pointer", fontSize: "inherit" }}
                  >
                    Configure path in Settings
                  </button>
                </small>
              </div>
            </div>
          </div>
        </section>
      </div>

      {/* Progress & Output State panel */}
      {isDownloading && (
        <section className="panel elevated-card fade-in" style={{ marginTop: "1.5rem" }}>
          <div style={{ display: "flex", alignItems: "center", gap: "1rem" }}>
            <div className="spinner theme-color" />
            <div style={{ flex: 1 }}>
              <h4 style={{ margin: 0 }}>{downloadStage === "firmware" ? "Downloading & Extracting..." : "Preparing..."}</h4>
              <p style={{ margin: "0.25rem 0 0", opacity: 0.8, fontSize: "0.9rem" }}>{downloadProgress}</p>
            </div>
          </div>
        </section>
      )}

      {downloadSuccess && (
        <section className="panel elevated-card fade-in" style={{ marginTop: "1.5rem", borderColor: "rgba(46, 204, 113, 0.2)" }}>
          <div style={{ display: "flex", gap: "0.75rem", alignItems: "flex-start" }}>
            <CheckCircle size={24} style={{ color: "#2ecc71", flexShrink: 0, marginTop: "2px" }} />
            <div>
              <h4 style={{ margin: 0, color: "#2ecc71" }}>Download & Extraction Complete!</h4>
              <p style={{ margin: "0.25rem 0 0", opacity: 0.9, fontSize: "0.9rem" }}>
                Firmware {selectedFirmware.version} update files have been successfully flat-extracted to your SD Card's <code style={{ color: "#2ecc71" }}>/firmware</code> directory.
              </p>
              <p style={{ margin: "0.5rem 0 0", opacity: 0.8, fontSize: "0.85rem", fontStyle: "italic" }}>
                You can now follow the Daybreak installation guide below to complete the update on your Switch!
              </p>
            </div>
          </div>
        </section>
      )}

      {downloadError && (
        <section className="panel elevated-card fade-in" style={{ marginTop: "1.5rem", borderColor: "rgba(231, 76, 60, 0.2)" }}>
          <div style={{ display: "flex", gap: "0.75rem", alignItems: "flex-start" }}>
            <AlertTriangle size={24} style={{ color: "#e74c3c", flexShrink: 0, marginTop: "2px" }} />
            <div>
              <h4 style={{ margin: 0, color: "#e74c3c" }}>Download Failed</h4>
              <p style={{ margin: "0.25rem 0 0", opacity: 0.9, fontSize: "0.9rem", fontFamily: "monospace" }}>
                {downloadError}
              </p>
              <p style={{ margin: "0.5rem 0 0", opacity: 0.8, fontSize: "0.85rem" }}>
                Check your internet connection, ensure the SD target directory is writeable, and check the custom mirror URL if active.
              </p>
            </div>
          </div>
        </section>
      )}

      {/* Daybreak Tutorial Guide Panel */}
      <section className="panel elevated-card" style={{ marginTop: "1.5rem" }}>
        <div className="panel-header">
          <div style={{ display: "flex", alignItems: "center", gap: "0.5rem" }}>
            <BookOpen size={20} className="theme-color" />
            <h3>3. Daybreak Offline Installation Guide</h3>
          </div>
          <small>Interactive guide showing how to securely apply the downloaded firmware on your Nintendo Switch.</small>
        </div>

        <div className="walkthrough-grid" style={{ display: "grid", gridTemplateColumns: "repeat(auto-fit, minmax(300px, 1fr))", gap: "1rem", marginTop: "1.25rem" }}>
          {installationSteps.map((step, idx) => (
            <div
              key={idx}
              onClick={() => toggleStep(idx)}
              onKeyDown={(event) => {
                if (event.key === "Enter" || event.key === " ") {
                  event.preventDefault();
                  toggleStep(idx);
                }
              }}
              role="button"
              tabIndex={0}
              className={`step-card elevated-card ${completedSteps[idx] ? "completed" : ""}`}
              style={{
                padding: "1rem",
                borderRadius: "8px",
                background: completedSteps[idx] ? "rgba(46, 204, 113, 0.05)" : "rgba(255, 255, 255, 0.02)",
                border: completedSteps[idx] ? "1px solid rgba(46, 204, 113, 0.2)" : "1px solid rgba(255, 255, 255, 0.04)",
                cursor: "pointer",
                transition: "all 0.2s ease"
              }}
            >
              <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", marginBottom: "0.5rem" }}>
                <span style={{
                  fontSize: "0.75rem",
                  fontWeight: "bold",
                  textTransform: "uppercase",
                  color: completedSteps[idx] ? "#2ecc71" : "var(--theme-color-primary)",
                  letterSpacing: "0.05em"
                }}>
                  Step {idx + 1}
                </span>
                {completedSteps[idx] ? (
                  <CheckCircle size={16} style={{ color: "#2ecc71" }} />
                ) : (
                  <ChevronRight size={16} style={{ opacity: 0.5 }} />
                )}
              </div>
              <h4 style={{ margin: "0 0 0.25rem", fontSize: "0.95rem", fontWeight: 600, color: completedSteps[idx] ? "#2ecc71" : "#ffffff" }}>
                {step.title}
              </h4>
              <p style={{ margin: 0, fontSize: "0.85rem", opacity: completedSteps[idx] ? 0.7 : 0.8, lineHeight: 1.4 }}>
                {step.desc}
              </p>
            </div>
          ))}
        </div>
      </section>
    </section>
  );
}
