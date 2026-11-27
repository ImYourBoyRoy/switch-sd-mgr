// ./src/views/UtilitiesView.tsx
/**
 * Composes the CFW utilities dashboard with focused utility panels.
 * Side effects live in useUtilities; presentation is delegated to the dashboard
 * and panel components so this route remains easy to review and test.
 */

import { PageHeader } from "../components/ui";
import { UtilitiesDashboard } from "./utilities/UtilitiesDashboard";
import { UtilitiesPanel } from "./utilities/UtilitiesPanel";
import { useUtilities } from "./utilities/useUtilities";

interface UtilitiesViewProps {
  sdRoot: string;
}

export function UtilitiesView({ sdRoot }: UtilitiesViewProps) {
  const utilities = useUtilities();

  return (
    <div className="view-container animate-fade-in">
      {utilities.activeSubTab === null ? (
        <>
          <PageHeader
            title="Premium Utilities"
            subtitle="Audit storage benchmarks, customize boot states, check network telemetry, and scan retro emulation BIOS signatures."
          />
          <UtilitiesDashboard sdRoot={sdRoot} onSelect={utilities.setActiveSubTab} />
        </>
      ) : (
        <UtilitiesPanel
          {...utilities}
          activeSubTab={utilities.activeSubTab}
          onBack={() => utilities.setActiveSubTab(null)}
        />
      )}
    </div>
  );
}
