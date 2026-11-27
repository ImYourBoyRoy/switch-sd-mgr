// ./src/views/utilities/UtilitiesDashboard.tsx
/**
 * Presents the CFW utilities launch grid and keeps navigation separate from
 * the utility implementations themselves.
 */

import {
  ClipboardCheck,
  Flame,
  HardDrive,
  Image as ImageIcon,
  Layers,
  Shield,
  Tv,
} from "lucide-react";
import type { SubTab } from "./types";

interface UtilitiesDashboardProps {
  sdRoot: string;
  onSelect: (tab: SubTab) => void;
}

const cards: Array<{
  tab: SubTab;
  title: string;
  description: string;
  action: string;
  icon: typeof ImageIcon;
}> = [
  {
    tab: "preflight",
    title: "SD Preflight",
    description: "Read-only check that tells a blank card from a working CFW card: filesystem, free space, boot entries, leftovers, backups and update-readiness.",
    action: "Run Preflight",
    icon: ClipboardCheck,
  },
  {
    tab: "logo",
    title: "Logo Customizer",
    description: "Inject a custom startup image directly into Hekate's boot process. Handles downscaling to 720x1280 uncompressed bitmaps.",
    action: "Launch Customizer",
    icon: ImageIcon,
  },
  {
    tab: "security",
    title: "Security Shield",
    description: "Audit offline SD hosts configuration blocklists and live network DNS resolutions to prevent telemetry ban risks.",
    action: "Launch Security Shield",
    icon: Shield,
  },
  {
    tab: "storage",
    title: "SD Card I/O Benchmark",
    description: "Measure filesystem throughput and verify that diagnostic data survives a write/read round trip.",
    action: "Launch Speed Test",
    icon: HardDrive,
  },
  {
    tab: "emulation",
    title: "Emulation Doctor",
    description: "Scan system directories against database MD5 hash checksums to verify legitimate BIOS files for RetroArch.",
    action: "Launch BIOS Doctor",
    icon: Tv,
  },
  {
    tab: "rcm",
    title: "RCM Injector Guide",
    description: "Interactive setup guide for triggering Recovery Mode (RCM) and mirroring boot bin payloads securely.",
    action: "View Guide",
    icon: Layers,
  },
  {
    tab: "sysmodules",
    title: "Background Sysmodules",
    description: "Inspect, toggle, and manage Atmosphere custom system modules like sys-clk, emuiibo, and sys-ftpd.",
    action: "Launch Manager",
    icon: Flame,
  },
  {
    tab: "backup",
    title: "SD Backup & Restore",
    description: "Zip and back up core custom firmware folders to local PC backups, then restore your workspace in one click.",
    action: "Launch Backup Suite",
    icon: HardDrive,
  },
];

export function UtilitiesDashboard({ sdRoot, onSelect }: UtilitiesDashboardProps) {
  return (
    <>
      {sdRoot && (
        <div className="glass-panel mt-2 p-3 flex-row items-center justify-between utilities-active-target">
          <span className="text-xs opacity-75">Active SD Target:</span>
          <span className="text-xs font-mono text-accent truncate utilities-active-target-path">{sdRoot}</span>
        </div>
      )}
      <div className="utilities-dashboard">
        {cards.map(({ tab, title, description, action, icon: Icon }) => (
          <article className="utility-dashboard-card elevated-card" key={tab}>
            <div className="utility-card-icon"><Icon size={22} /></div>
            <h3>{title}</h3>
            <p>{description}</p>
            <button className="btn-primary" onClick={() => onSelect(tab)}>{action}</button>
          </article>
        ))}
      </div>
    </>
  );
}
