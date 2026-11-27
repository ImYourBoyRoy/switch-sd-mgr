// ./src/views/ConfigView.tsx
/** Configuration inventory, structured editor, raw diff, and backup controls. */
import type { Dispatch, SetStateAction } from "react";
import { FilePlus2, MousePointerClick, Save, Sparkles, Flame, Play } from "lucide-react";
import { EmptyStateCard, PageHeader, PathValue } from "../components/ui";
import type {
  ConfigCreateMode,
  ConfigCreationOptions,
  ConfigSchema,
  StructuredConfigChange,
  SwitchIni,
} from "../app-types";

interface ConfigViewProps {
  manageableConfigs: Record<string, ConfigSchema>;
  selectedConfigId: string | null;
  selectConfig: (id: string) => void;
  isConfigLoading: boolean;
  missingConfig: ConfigCreationOptions | null;
  createMissingConfig: (mode: ConfigCreateMode) => void;
  currentConfig: SwitchIni | null;
  setCurrentConfig: Dispatch<SetStateAction<SwitchIni | null>>;
  structuredConfigChanges: StructuredConfigChange[];
  openStructuredPreview: () => void;
  rawConfigContent: string;
  setRawConfigContent: (value: string) => void;
  openRawPreview: () => void;
  saveRawConfig: () => void;
}

export function ConfigView({
  manageableConfigs,
  selectedConfigId,
  selectConfig,
  isConfigLoading,
  missingConfig,
  createMissingConfig,
  currentConfig,
  setCurrentConfig,
  structuredConfigChanges,
  openStructuredPreview,
  rawConfigContent,
  setRawConfigContent,
  openRawPreview,
  saveRawConfig,
}: ConfigViewProps) {
  const selectedSchema = selectedConfigId ? manageableConfigs[selectedConfigId] : null;
  const isTextEditor = Boolean(selectedSchema?.editable_as_text);

  const missingTitle = selectedSchema?.file_type === "hosts" ? "Hosts file not created yet" : "Config file not created yet";
  const missingDescription = selectedSchema?.file_type === "hosts"
    ? "Create it with the managed rules, start with a blank hosts file, or leave it untouched until Atmosphere is in place."
    : "Create it from the packaged template, use managed defaults, or start with a blank file if you want to author it manually.";

  return (
    <section className="view fade-in">
      <PageHeader
        title="Config Manager"
        subtitle="Edit structured config targets cleanly, create missing files with clear intent, and preview changes before saving."
      />
      <div className="config-layout">
        <aside className="config-nav elevated-card">
          {Object.entries(manageableConfigs).map(([id, schema]) => (
            <button
              key={id}
              className={`config-tab ${selectedConfigId === id ? "active" : ""}`}
              onClick={() => selectConfig(id)}
            >
              <strong>{schema.display_name}</strong>
              <small>{schema.description || ""}</small>
            </button>
          ))}
        </aside>

        <div className="panel elevated-card config-panel">
          {selectedConfigId == null && (
            <EmptyStateCard
              title="Choose a config target"
              description="Pick a managed file from the left to inspect it, create it if it is missing, and preview changes before writing anything."
            />
          )}

          {isConfigLoading && <div className="loading-copy">Loading selected config…</div>}

          {selectedConfigId && missingConfig && !isConfigLoading && (
            <div className="missing-config-state">
              <EmptyStateCard
                title={missingTitle}
                description={missingDescription}
                actions={
                  <div className="button-row compact-row">
                    <button
                      className="btn-primary"
                      onClick={() => createMissingConfig(missingConfig.recommended_mode as ConfigCreateMode)}
                    >
                      <Sparkles size={16} />
                      {missingConfig.recommended_label}
                    </button>
                    {missingConfig.template_available && missingConfig.recommended_mode !== "template" && (
                      <button className="btn-secondary" onClick={() => createMissingConfig("template")}>
                        Create from template
                      </button>
                    )}
                    {missingConfig.managed_content_available && missingConfig.recommended_mode !== "managed" && (
                      <button className="btn-secondary" onClick={() => createMissingConfig("managed")}>
                        Create with managed defaults
                      </button>
                    )}
                    <button className="btn-ghost" onClick={() => createMissingConfig("empty")}>
                      <FilePlus2 size={16} />
                      Create empty file
                    </button>
                  </div>
                }
              />

              <div className="missing-config-meta elevated-subcard">
                <div className="field-stack">
                  <span className="form-label">Destination path</span>
                  <PathValue path={missingConfig.path} />
                </div>
                <div className="field-stack">
                  <span className="form-label">Recommended approach</span>
                  <p className="inline-note">{missingConfig.helper_text}</p>
                </div>
                {missingConfig.managed_content_label ? (
                  <div className="field-stack">
                    <span className="form-label">Managed content</span>
                    <p className="inline-note">{missingConfig.managed_content_label}</p>
                  </div>
                ) : null}
              </div>
            </div>
          )}

          {currentConfig && !isConfigLoading && (
            <div className="settings-list">
              {selectedConfigId === "hekate_ipl" ? (
                <HekateVisualConfigurator
                  currentConfig={currentConfig}
                  setCurrentConfig={setCurrentConfig}
                  structuredConfigChanges={structuredConfigChanges}
                  openStructuredPreview={openStructuredPreview}
                />
              ) : (
                <>
                  {currentConfig.sections_order.map((section) => (
                    <div key={section} className="section-block elevated-subcard">
                      <h3>{section}</h3>
                      {Object.entries(currentConfig.sections[section] || {}).map(([key, entry]) => (
                        <div key={key} className="form-stack form-stack-inline">
                          <div className="field-copy">
                            <strong>{key}</strong>
                            <small>{entry.value_type || "value"}</small>
                          </div>
                          <input
                            value={entry.value}
                            onChange={(event) =>
                              setCurrentConfig((draft) => {
                                if (!draft) {
                                  return draft;
                                }
                                const next = structuredClone(draft);
                                next.sections[section][key].value = event.target.value;
                                return next;
                              })
                            }
                          />
                        </div>
                      ))}
                    </div>
                  ))}
                  <div className="button-row compact-row">
                    <button
                      className="btn-secondary"
                      disabled={!structuredConfigChanges.length}
                      onClick={openStructuredPreview}
                    >
                      <MousePointerClick size={16} />
                      Preview changes
                    </button>
                    <small className="inline-helper">
                      {structuredConfigChanges.length
                        ? `${structuredConfigChanges.length} staged change(s) ready`
                        : "No staged structured config changes yet."}
                    </small>
                  </div>
                </>
              )}
            </div>
          )}

          {selectedConfigId && isTextEditor && !missingConfig && !isConfigLoading && (
            <div className="editor-stack">
              <textarea
                className="editor-area"
                value={rawConfigContent}
                onChange={(event) => setRawConfigContent(event.target.value)}
              />
              <div className="button-row compact-row">
                <button className="btn-secondary" onClick={openRawPreview}>
                  <MousePointerClick size={16} />
                  Preview diff
                </button>
                <button className="btn-primary" onClick={saveRawConfig}>
                  <Save size={16} />
                  Save
                </button>
              </div>
            </div>
          )}
        </div>
      </div>
    </section>
  );
}

function HekateVisualConfigurator({
  currentConfig,
  setCurrentConfig,
  structuredConfigChanges,
  openStructuredPreview,
}: {
  currentConfig: SwitchIni;
  setCurrentConfig: Dispatch<SetStateAction<SwitchIni | null>>;
  structuredConfigChanges: StructuredConfigChange[];
  openStructuredPreview: () => void;
}) {
  const launchProfiles = currentConfig.sections_order.filter((s) => s !== "config");

  const updateHekateValue = (section: string, key: string, val: string) => {
    setCurrentConfig((draft) => {
      if (!draft) return draft;
      const next = structuredClone(draft);
      if (!next.sections[section]) next.sections[section] = {};
      if (!next.sections[section][key]) {
        next.sections[section][key] = { value: val, value_type: null, enabled: true };
      } else {
        next.sections[section][key].value = val;
      }
      return next;
    });
  };

  const getAutobootValue = () => {
    const val = currentConfig.sections.config?.autoboot?.value || "0";
    if (val === "0") return "0";
    const idx = parseInt(val, 10);
    if (!isNaN(idx) && idx > 0 && idx <= launchProfiles.length) {
      return launchProfiles[idx - 1];
    }
    return val;
  };

  const bootwait = parseInt(currentConfig.sections.config?.bootwait?.value || "1", 10);
  const backlight = parseInt(currentConfig.sections.config?.backlight?.value || "100", 10);
  const autohosoff = currentConfig.sections.config?.autohosoff?.value === "1";
  const autonogc = currentConfig.sections.config?.autonogc?.value === "1";

  return (
    <div className="hekate-visual-container flex-col gap-6" style={{ display: "flex", flexDirection: "column", gap: "24px" }}>
      {/* 1. Global config parameters */}
      <div className="hekate-section elevated-subcard p-4" style={{ padding: "16px", borderRadius: "8px", background: "rgba(255, 255, 255, 0.01)" }}>
        <h3 className="text-md font-bold mb-3 border-bottom pb-2 flex-row items-center gap-2" style={{ display: "flex", alignItems: "center", gap: "8px", borderBottom: "1px solid var(--border)", paddingBottom: "8px", marginBottom: "16px" }}>
          <Sparkles size={16} className="text-accent" />
          Global Boot Settings
        </h3>

        <div className="hekate-form-grid" style={{ display: "grid", gridTemplateColumns: "repeat(auto-fit, minmax(220px, 1fr))", gap: "16px" }}>
          {/* Autoboot */}
          <div className="form-stack" style={{ display: "flex", flexDirection: "column", gap: "6px" }}>
            <label htmlFor="hekate-autoboot" className="form-label" style={{ fontWeight: "600", fontSize: "0.85rem" }}>Autoboot Target</label>
            <select
              id="hekate-autoboot"
              className="form-input"
              value={getAutobootValue()}
              onChange={(e) => updateHekateValue("config", "autoboot", e.target.value)}
              style={{ padding: "8px", borderRadius: "6px", background: "var(--input-bg)", border: "1px solid var(--border)", color: "#fff" }}
            >
              <option value="0">Disabled (Show Hekate Menu)</option>
              {launchProfiles.map((p) => (
                <option key={p} value={p}>{p}</option>
              ))}
            </select>
            <span className="input-helper" style={{ fontSize: "0.75rem", opacity: "0.7" }}>Select target profile to boot automatically on startup.</span>
          </div>

          {/* Boot Delay Slider */}
          <div className="form-stack" style={{ display: "flex", flexDirection: "column", gap: "6px" }}>
            <label className="form-label flex-row justify-between w-full" style={{ display: "flex", justifyContent: "space-between", fontWeight: "600", fontSize: "0.85rem" }}>
              <span>Bootwait Delay</span>
              <span className="text-accent font-bold">{bootwait}s</span>
            </label>
            <input
              type="range"
              min="0"
              max="15"
              value={bootwait}
              onChange={(e) => updateHekateValue("config", "bootwait", e.target.value)}
              className="w-full mt-2"
            />
            <span className="input-helper" style={{ fontSize: "0.75rem", opacity: "0.7" }}>Hold Vol- during this delay to force Hekate menu.</span>
          </div>

          {/* Backlight Slider */}
          <div className="form-stack" style={{ display: "flex", flexDirection: "column", gap: "6px" }}>
            <label className="form-label flex-row justify-between w-full" style={{ display: "flex", justifyContent: "space-between", fontWeight: "600", fontSize: "0.85rem" }}>
              <span>Screen Backlight</span>
              <span className="text-accent font-bold">{backlight}%</span>
            </label>
            <input
              type="range"
              min="20"
              max="100"
              step="10"
              value={backlight}
              onChange={(e) => updateHekateValue("config", "backlight", e.target.value)}
              className="w-full mt-2"
            />
            <span className="input-helper" style={{ fontSize: "0.75rem", opacity: "0.7" }}>Adjust Hekate menu panel brightness.</span>
          </div>
        </div>

        {/* Autohosoff & Autonogc */}
        <div className="flex-row gap-4 items-center justify-between border-top pt-4 mt-4" style={{ display: "flex", justifyContent: "space-between", gap: "16px", borderTop: "1px solid var(--border)", paddingTop: "16px", marginTop: "16px" }}>
          <div className="flex-row gap-3 items-center" style={{ display: "flex", alignItems: "center", gap: "12px" }}>
            <label className="toggle-switch" aria-label="Automatically power off HOS on low battery">
              <input
                type="checkbox"
                checked={autohosoff}
                onChange={(e) => updateHekateValue("config", "autohosoff", e.target.checked ? "1" : "0")}
              />
              <span className="toggle-slider"></span>
            </label>
            <div className="flex-col">
              <span className="text-xs font-semibold" style={{ display: "block" }}>Auto HOS Off</span>
              <span className="text-xxs opacity-70">Shut down if battery is low on payload injection</span>
            </div>
          </div>

          <div className="flex-row gap-3 items-center" style={{ display: "flex", alignItems: "center", gap: "12px" }}>
            <label className="toggle-switch" aria-label="Prevent gamecard boot and fuse burning">
              <input
                type="checkbox"
                checked={autonogc}
                onChange={(e) => updateHekateValue("config", "autonogc", e.target.checked ? "1" : "0")}
              />
              <span className="toggle-slider"></span>
            </label>
            <div className="flex-col">
              <span className="text-xs font-semibold" style={{ display: "block" }}>Prevent Gamecard Boot (NoGC)</span>
              <span className="text-xxs opacity-70">Disable game card slot to prevent firmware burn fuses</span>
            </div>
          </div>
        </div>
      </div>

      {/* 2. Boot Profiles List */}
      <div className="hekate-section elevated-subcard p-4" style={{ padding: "16px", borderRadius: "8px", background: "rgba(255, 255, 255, 0.01)" }}>
        <h3 className="text-md font-bold mb-3 border-bottom pb-2" style={{ borderBottom: "1px solid var(--border)", paddingBottom: "8px", marginBottom: "16px" }}>
          Launch Profiles ({launchProfiles.length})
        </h3>

        <div className="profiles-list-container flex-col gap-3" style={{ display: "flex", flexDirection: "column", gap: "12px" }}>
          {launchProfiles.map((p) => {
            const prof = currentConfig.sections[p] || {};
            const isAtmosphere = prof.fss0?.value?.includes("atmosphere") || prof.atmosphere?.value || false;

            return (
              <div key={p} className="profile-row p-3 border rounded flex-row justify-between items-center" style={{ display: "flex", justifyContent: "space-between", alignItems: "center", padding: "12px", background: "rgba(255,255,255,0.02)", border: "1px solid var(--border)", borderRadius: "6px" }}>
                <div className="flex-row gap-3 items-center" style={{ display: "flex", alignItems: "center", gap: "12px" }}>
                  <div className="profile-icon-circle bg-accent-dim" style={{ width: "36px", height: "36px", borderRadius: "50%", display: "flex", alignItems: "center", justifyContent: "center", background: "rgba(var(--accent-rgb), 0.15)" }}>
                    {isAtmosphere ? (
                      <Flame size={18} className="text-accent animate-pulse" />
                    ) : (
                      <Play size={18} className="text-accent" />
                    )}
                  </div>
                  <div className="flex-col">
                    <strong className="text-sm" style={{ display: "block" }}>{p}</strong>
                    <span className="text-xxs opacity-70">
                      {prof.fss0?.value ? `FSS0: ${prof.fss0.value}` : prof.payload?.value ? `Payload: ${prof.payload.value}` : "Custom Target"}
                    </span>
                  </div>
                </div>

                <div className="flex-row gap-2">
                  <span className={`status-pill ${isAtmosphere ? "up_to_date" : "pending_install"}`}>
                    {isAtmosphere ? "Atmosphere Boot" : "Direct Payload"}
                  </span>
                </div>
              </div>
            );
          })}
        </div>
      </div>

      {/* 3. Action / Preview bar */}
      <div className="button-row compact-row border-top pt-4" style={{ display: "flex", alignItems: "center", gap: "12px", borderTop: "1px solid var(--border)", paddingTop: "16px" }}>
        <button
          className="btn-secondary"
          disabled={!structuredConfigChanges.length}
          onClick={openStructuredPreview}
        >
          <MousePointerClick size={16} />
          Preview Hekate changes
        </button>
        <small className="inline-helper">
          {structuredConfigChanges.length
            ? `${structuredConfigChanges.length} staged change(s) ready`
            : "No staged Hekate config changes yet."}
        </small>
      </div>
    </div>
  );
}
