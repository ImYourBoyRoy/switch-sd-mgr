// ./src/views/games/Onboarding.tsx
/**
 * The first screen with no card attached: what to do, and one Look again. Shared by every screen that needs a card. Look again answers out loud
 * (it is looking; it found nothing, and what to check) so a press never seems to do nothing. Inside Games a second, quiet button offers the one
 * thing that needs no card: the person's own game folders.
 */
import { useContext, useEffect, useRef, useState } from "react";
import { FolderOpen, RefreshCw, ShieldCheck, Usb } from "lucide-react";
import { t } from "../../i18n";
import { PageHeadingLevel } from "../../components/ui";
import { Button } from "../../components/kit";

export function Onboarding({ onRefresh, openFolders }: { onRefresh: () => void | Promise<void>; /** Games only: the folders on this computer need no card. */ openFolders?: () => void }) {
  const Heading = useContext(PageHeadingLevel) === 2 ? "h2" : "h1";
  const steps = [t("onboarding.step1"), t("onboarding.step2"), t("onboarding.step3")];
  const [looking, setLooking] = useState(false);
  const [lookedOnce, setLookedOnce] = useState(false);
  const alive = useRef(true);
  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);
  const look = async () => {
    setLooking(true);
    try {
      await onRefresh();
    } finally {
      // When a card appears this screen is replaced; only a look that found nothing gets here.
      if (alive.current) {
        setLooking(false);
        setLookedOnce(true);
      }
    }
  };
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
        <Button variant="primary" size="lg" icon={<RefreshCw size={16} aria-hidden="true" />} onClick={() => void look()} disabled={looking}>
          {looking ? t("onboarding.looking") : t("onboarding.refresh")}
        </Button>
        <p className="onboarding-result" role="status" aria-live="polite">
          {looking ? t("onboarding.looking.status") : lookedOnce ? t("onboarding.none") : ""}
        </p>
        {openFolders ? (
          <Button icon={<FolderOpen size={16} aria-hidden="true" />} onClick={openFolders}>
            {t("onboarding.folders")}
          </Button>
        ) : null}
        <p className="onboarding-safe">
          <ShieldCheck size={16} aria-hidden="true" /> {t("onboarding.safe")}
        </p>
      </section>
    </div>
  );
}
