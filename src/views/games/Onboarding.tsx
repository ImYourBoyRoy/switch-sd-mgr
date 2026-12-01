// ./src/views/games/Onboarding.tsx
/** The first screen with no card attached: what to do, and one Look again. Shared by every screen that needs a card. */
import { RefreshCw, Usb } from "lucide-react";
import { t } from "../../i18n";
import { EmptyState } from "../../components/kit";

export function Onboarding({ onRefresh }: { onRefresh: () => void }) {
  return (
    <div className="view view-narrow onboarding">
      <EmptyState
        icon={<Usb size={36} strokeWidth={1.5} />}
        title={t("onboarding.title")}
        body={t("onboarding.body")}
        action={
          <div className="onboarding-steps">
            <ol>
              <li>{t("onboarding.step1")}</li>
              <li>{t("onboarding.step2")}</li>
              <li>{t("onboarding.step3")}</li>
            </ol>
            <p className="drawer-note">{t("onboarding.safe")}</p>
            <button type="button" className="btn-primary" onClick={onRefresh}>
              <RefreshCw size={16} aria-hidden="true" /> {t("onboarding.refresh")}
            </button>
          </div>
        }
      />
    </div>
  );
}
