// ./src/views/homebrew/WhereFrom.tsx
/**
 * "Where updates come from", in plain words and from what the engine reported: the places the newest versions are looked up, how many apps each
 * answered for, when they were last asked, and that nothing is downloaded until a plan has been read and confirmed. Read only: the lists are the app's
 * own (the starter list and the Homebrew App Store), so there is nothing here to edit.
 */
import { t } from "../../i18n";
import type { CardStatus, CareStatusView } from "../../api/careTypes";
import { Fold } from "../../components/kit";
import { onlineLine } from "../care/careModel";
import { originsOf } from "./homebrewModel";

export function WhereFrom({ status, view }: { status: CardStatus; view: CareStatusView | null }) {
  const o = originsOf(status);
  const online = view ? onlineLine(view.online) : null;
  return (
    <section className="hb-where" aria-label={t("homebrew.where.title")}>
      <Fold title={t("homebrew.where.title")}>
        <ul className="hb-where-list">
          <li>
            <span className="care-name">{t("homebrew.where.startup")}</span>
            <span className="care-sub">{t("homebrew.where.startup.sub")}</span>
          </li>
          <li>
            <span className="care-name">{t("homebrew.where.store")}</span>
            <span className="care-sub">
              {o.catalogue ? t(o.catalogue.from === "mirror" ? "homebrew.where.store.mirror" : "homebrew.where.store.sub", { count: o.catalogue.packages }) : t("care.apps.noCatalogue")}
              {o.store > 0 ? ` · ${t("homebrew.where.answered", { count: o.store })}` : ""}
            </span>
          </li>
          <li>
            <span className="care-name">{t("homebrew.where.github")}</span>
            <span className="care-sub">
              {t("homebrew.where.github.sub")}
              {o.github > 0 ? ` · ${t("homebrew.where.answered", { count: o.github })}` : ""}
            </span>
          </li>
          {o.byHand > 0 ? (
            <li>
              <span className="care-name">{t("homebrew.where.byHand")}</span>
              <span className="care-sub">{t("homebrew.where.byHand.sub", { count: o.byHand })}</span>
            </li>
          ) : null}
          {o.unchecked > 0 ? (
            <li>
              <span className="care-name">{t("homebrew.where.unchecked")}</span>
              <span className="care-sub">{t("homebrew.where.unchecked.sub", { count: o.unchecked })}</span>
            </li>
          ) : null}
        </ul>
        {online ? <p className="care-quiet">{online.text}</p> : null}
        <p className="job-note">{t("homebrew.where.safe")}</p>
      </Fold>
    </section>
  );
}
