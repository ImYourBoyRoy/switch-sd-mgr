// ./src/views/games/Onboarding.tsx
/** The first screen with no card attached: what to do, and one Look again. Shared by every screen that needs a card. */
import { useContext } from "react";
import { RefreshCw, ShieldCheck, Usb } from "lucide-react";
import { t } from "../../i18n";
import { PageHeadingLevel } from "../../components/ui";
import { Button } from "../../components/kit";

export function Onboarding({ onRefresh }: { onRefresh: () => void }) {
  const Heading = useContext(PageHeadingLevel) === 2 ? "h2" : "h1";
  const steps = [t("onboarding.step1"), t("onboarding.step2"), t("onboarding.step3")];
  return (
    <div className="view care-view onboarding">
      <section className="onboarding-hero" aria-labelledby="onboarding-title">
        <span className="onboarding-icon" aria-hidden="true">
          <Usb size={36} strokeWidth={1.75} />
        </span>
        <Heading id="onboarding-title">{t("onboarding.title")}</Heading>
        <p className="onboarding-body">{t("onboarding.body")}</p>
        <ol className="onboarding-steps">
          {steps.map((text, index) => (
            <li key={text} className="onboarding-step">
              <span className="onboarding-num" aria-hidden="true">
                {index + 1}
              </span>
              {text}
            </li>
          ))}
        </ol>
        <Button variant="primary" size="lg" icon={<RefreshCw size={16} aria-hidden="true" />} onClick={onRefresh}>
          {t("onboarding.refresh")}
        </Button>
        <p className="onboarding-safe">
          <ShieldCheck size={16} aria-hidden="true" /> {t("onboarding.safe")}
        </p>
      </section>
    </div>
  );
}
