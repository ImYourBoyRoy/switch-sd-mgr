// ./src/views/CatalogView.tsx
/** Catalog browser for package sources and available CFW components. */
import { useState, useMemo, useEffect } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Download, Search, CheckCircle2, RefreshCw, Gamepad2, Cpu, FileCode, Layers } from "lucide-react";
import { EmptyStateCard, PageHeader, ProgressPanel } from "../components/ui";
import type { UpdateResult, SourceRecord, HomebrewMeta } from "../app-types";

interface CatalogViewProps {
  updates: UpdateResult[];
  sources: SourceRecord[];
  homebrew: Record<string, HomebrewMeta>;
  isSearching: boolean;
  isUpdating: boolean;
  runUpdate: (ids: string[]) => void;
  fetchUpdates: () => void;
  progress: {
    stage: string;
    message: string;
    source_id?: string;
    current?: number;
    total?: number;
  } | null;
}

function CatalogIcon({ iconPath, id, category }: { iconPath: string | null; id: string; category?: string }) {
  const [src, setSrc] = useState<string | null>(null);

  useEffect(() => {
    if (!iconPath) {
      setSrc(null);
      return;
    }

    const loadIcon = async () => {
      try {
        const bytes = await invoke<number[]>("cmd_get_icon", { name: iconPath });
        if (bytes && bytes.length > 0) {
          const uint8 = new Uint8Array(bytes);
          let binary = "";
          const len = uint8.byteLength;
          for (let i = 0; i < len; i++) {
            binary += String.fromCharCode(uint8[i]);
          }
          const base64 = window.btoa(binary);
          const ext = iconPath.toLowerCase().endsWith(".png") ? "png" : "jpeg";
          setSrc(`data:image/${ext};base64,${base64}`);
        }
      } catch {
        setSrc(null);
      }
    };

    void loadIcon();
  }, [iconPath]);

  if (src) {
    return <img src={src} alt="App Icon" className="catalog-icon-img" style={{ width: "36px", height: "36px", borderRadius: "6px", objectFit: "cover" }} />;
  }

  const catLower = (category || "").toLowerCase();
  if (catLower.includes("sysmodule") || id.startsWith("sys-")) {
    return <Cpu size={20} className="text-accent" style={{ opacity: 0.8 }} />;
  }
  if (catLower.includes("firmware") || id.includes("firmware")) {
    return <Layers size={20} className="text-accent" style={{ opacity: 0.8 }} />;
  }
  if (catLower.includes("config") || id.includes("config")) {
    return <FileCode size={20} className="text-accent" style={{ opacity: 0.8 }} />;
  }

  return <Gamepad2 size={20} className="muted-color" style={{ opacity: 0.7 }} />;
}

export function CatalogView({
  updates,
  sources,
  homebrew,
  isSearching,
  isUpdating,
  runUpdate,
  fetchUpdates,
  progress,
}: CatalogViewProps) {
  const [searchQuery, setSearchQuery] = useState("");
  const [activeCategory, setActiveCategory] = useState<string>("all");

  const matchedIcon = useMemo(() => {
    const map: Record<string, string> = {};
    Object.entries(homebrew).forEach(([path, meta]) => {
      if (meta.icon_path) {
        const filename = path.split("/").pop()?.toLowerCase() || "";
        const nameWithoutExt = filename.replace(/\.(nro|ovl)$/, "");
        map[nameWithoutExt] = meta.icon_path;
        
        const cleanTitle = meta.title.toLowerCase().replace(/\s+/g, "-");
        map[cleanTitle] = meta.icon_path;
      }
    });
    return map;
  }, [homebrew]);

  // Build a map of source metadata by ID
  const sourceMetaMap = useMemo(() => {
    const map: Record<string, SourceRecord> = {};
    sources.forEach((s) => {
      map[s.id] = s;
    });
    return map;
  }, [sources]);

  // Categories list
  const categories = useMemo(() => {
    const cats = new Set<string>();
    updates.forEach((item) => {
      const meta = sourceMetaMap[item.id];
      const cat = meta?.category || item.install_phase || "general";
      cats.add(cat);
    });
    return ["all", ...Array.from(cats)];
  }, [updates, sourceMetaMap]);

  // Filter packages
  const filteredPackages = useMemo(() => {
    return updates.filter((item) => {
      const meta = sourceMetaMap[item.id];
      const category = meta?.category || item.install_phase || "general";
      const matchesCategory = activeCategory === "all" || category === activeCategory;

      const term = searchQuery.toLowerCase();
      const matchesSearch =
        item.name.toLowerCase().includes(term) ||
        item.id.toLowerCase().includes(term) ||
        (meta?.description || "").toLowerCase().includes(term);

      return matchesCategory && matchesSearch;
    });
  }, [updates, activeCategory, searchQuery, sourceMetaMap]);

  return (
    <section className="view fade-in">
      <PageHeader
        title="App Store Catalog"
        subtitle="Browse, search, and install popular custom homebrews, system modules, and boot config layers in one click."
        actions={
          <button className="btn-secondary" onClick={fetchUpdates} disabled={isSearching}>
            <RefreshCw size={16} className={isSearching ? "spin" : ""} />
            Sync Catalog
          </button>
        }
      />

      <div className="updates-shell">
        <ProgressPanel progress={progress} isUpdating={isUpdating} isSearching={isSearching} />

        {/* Toolbar */}
        <div className="updates-toolbar elevated-card">
          <div className="search-box">
            <Search size={16} />
            <input
              value={searchQuery}
              onChange={(e) => setSearchQuery(e.target.value)}
              placeholder="Search catalog by name, ID, or description..."
            />
          </div>
          <div className="category-filters flex-row gap-2" style={{ display: "flex", gap: "8px", overflowX: "auto", maxWidth: "60%" }}>
            {categories.map((cat) => (
              <button
                key={cat}
                className={`btn btn-xs ${activeCategory === cat ? "btn-primary" : "btn-secondary"}`}
                onClick={() => setActiveCategory(cat)}
                style={{ textTransform: "capitalize", padding: "4px 10px", fontSize: "0.75rem", borderRadius: "12px" }}
              >
                {cat === "all" ? "All Apps" : cat}
              </button>
            ))}
          </div>
        </div>

        {/* Catalog Grid */}
        {filteredPackages.length === 0 ? (
          <EmptyStateCard
            title="No packages found"
            description="Adjust your search terms or verify that your catalog download sources are enabled."
          />
        ) : (
          <div className="updates-grid mt-4" style={{ display: "grid", gridTemplateColumns: "repeat(auto-fill, minmax(280px, 1fr))", gap: "16px" }}>
            {filteredPackages.map((item) => {
              const meta = sourceMetaMap[item.id];
              const desc = meta?.description || "No description available for this package.";
              const isInstalled = item.installed;
              const hasUpdate = item.status === "update_available";

              return (
                <article key={item.id} className="utility-dashboard-card elevated-card p-4" style={{ display: "flex", flexDirection: "column", height: "100%", justifyContent: "space-between" }}>
                  <div>
                    <div className="flex-row justify-between items-start" style={{ display: "flex", justifyContent: "space-between", alignItems: "flex-start", width: "100%", gap: "12px" }}>
                      <div style={{ display: "flex", gap: "10px", alignItems: "center", minWidth: 0, flexGrow: 1 }}>
                        <div className="homebrew-icon-container" style={{ width: "36px", height: "36px", display: "flex", alignItems: "center", justifyContent: "center", borderRadius: "6px", background: "rgba(255,255,255,0.03)", flexShrink: 0 }}>
                          <CatalogIcon iconPath={matchedIcon[item.id]} id={item.id} category={meta?.category || item.install_phase} />
                        </div>
                        <div className="flex-col" style={{ minWidth: 0 }}>
                          <h3 style={{ margin: 0, fontSize: "1.05rem", fontWeight: "bold", overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>{item.name}</h3>
                          <span className="font-mono text-xxs opacity-60">ID: {item.id}</span>
                        </div>
                      </div>
                      <span className={`status-pill ${isInstalled ? (hasUpdate ? "pending_install" : "up_to_date") : "not_installed"}`} style={{ flexShrink: 0 }}>
                        {isInstalled ? (hasUpdate ? "Update Available" : "Installed") : "Not Installed"}
                      </span>
                    </div>

                    <p className="text-xs opacity-85 mt-2" style={{ lineClamp: 3, display: "-webkit-box", WebkitLineClamp: 3, WebkitBoxOrient: "vertical", overflow: "hidden", minHeight: "3.2rem" }}>
                      {desc}
                    </p>
                  </div>

                  <div className="mt-4 border-top pt-3" style={{ borderTop: "1px solid var(--border)", paddingTop: "12px" }}>
                    <div className="flex-row justify-between items-center text-xxs opacity-75 mb-3" style={{ display: "flex", justifyContent: "space-between", fontSize: "0.75rem" }}>
                      <span>Installed: <strong className="font-mono">{item.local_version || "—"}</strong></span>
                      <span>Latest: <strong className="font-mono">{item.remote_version || "—"}</strong></span>
                    </div>

                    {!isInstalled ? (
                      <button
                        className="btn-primary w-full flex-row items-center justify-center gap-2"
                        style={{ display: "flex", width: "100%" }}
                        onClick={() => runUpdate([item.id])}
                        disabled={isUpdating}
                      >
                        <Download size={14} />
                        Download & Install
                      </button>
                    ) : hasUpdate ? (
                      <button
                        className="btn-primary w-full flex-row items-center justify-center gap-2"
                        style={{ display: "flex", width: "100%" }}
                        onClick={() => runUpdate([item.id])}
                        disabled={isUpdating}
                      >
                        <RefreshCw size={14} />
                        Upgrade App
                      </button>
                    ) : (
                      <button
                        className="btn-secondary w-full flex-row items-center justify-center gap-2"
                        style={{ display: "flex", width: "100%" }}
                        disabled
                      >
                        <CheckCircle2 size={14} className="text-success" />
                        Up to Date
                      </button>
                    )}
                  </div>
                </article>
              );
            })}
          </div>
        )}
      </div>
    </section>
  );
}
