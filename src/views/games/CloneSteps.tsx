// ./src/views/games/CloneSteps.tsx
/**
 * The first two steps of the Clone card flow: the card to copy from (a list of cards, one picked) and where the copy goes (a plugged-in card, or just a size to
 * plan for). The second says plainly what will be erased, shows the main card as a card that is never written to, never offers the card being copied, and
 * checks the size against what the engine planned. Everything here only chooses; the plan is read-only.
 */
import { useId } from "react";
import { Lock, TriangleAlert } from "lucide-react";
import { t } from "../../i18n";
import { formatBytes } from "../../api/format";
import type { CardInfo, ClonePlan, SpaceCheck } from "../../api/types";
import { SpaceCheckBar } from "../../components/kit";
import { cloneDestination, destinationChoices, isMainCard } from "./cloneState";
import type { CloneChoices } from "./cloneState";

const PRESETS_GB = [64, 128, 256, 512, 1000];

/** One plain line about the card chosen to copy from: what it holds. */
export function sourceFacts(plan: ClonePlan): string {
  const s = plan.source;
  const parts = [t("clone.source.facts", { used: formatBytes(s.usedBytes + (s.emummcBytes ?? 0)), size: formatBytes(s.sizeBytes ?? 0) })];
  parts.push(t(s.hasEmummc ? (s.emummcKind === "partition" ? "clone.source.emummc.partition" : s.emummcKind === "file" ? "clone.source.emummc.file" : "clone.source.emummc.unknown") : "clone.source.emummc.none"));
  if (s.systemSoftware) parts.push(t("clone.source.system", { version: s.systemSoftware }));
  return parts.join(" ");
}

function CardRow({ card, name, checked, disabled, tag, onPick }: { card: CardInfo; name: string; checked: boolean; disabled?: boolean; tag?: string; onPick: () => void }) {
  return (
    <li className="clone-card" data-checked={checked ? "true" : "false"} data-disabled={disabled ? "true" : undefined}>
      <label>
        <input type="radio" name={name} value={card.id} checked={checked} disabled={disabled} onChange={onPick} />
        <span className="clone-card-name">{card.label}</span>
        <span className="clone-card-size num">{formatBytes(card.sizeBytes)}</span>
        {tag ? (
          <span className="clone-card-tag">
            {disabled ? <Lock size={13} aria-hidden="true" /> : null}
            {tag}
          </span>
        ) : null}
      </label>
    </li>
  );
}

export function SourceStep({ cards, choices, plan, stale, onPick }: { cards: CardInfo[]; choices: CloneChoices; plan: ClonePlan | null; stale: boolean; onPick: (id: string) => void }) {
  const name = useId();
  return (
    <section className="clone-step" aria-labelledby="clone-step-title">
      <h2 id="clone-step-title">{t("clone.step.from")}</h2>
      <p className="clone-line">{t("clone.source.line")}</p>
      <ul className="clone-cards" role="radiogroup" aria-label={t("clone.source.label")}>
        {cards.map((c) => (
          <CardRow key={c.id} card={c} name={name} checked={choices.source === c.id} tag={isMainCard(c) ? t("clone.source.main") : undefined} onPick={() => onPick(c.id)} />
        ))}
      </ul>
      <p className="clone-facts" aria-live="polite">
        {plan && !stale ? sourceFacts(plan) : choices.source ? t("clone.source.reading") : ""}
      </p>
    </section>
  );
}

export function TargetStep({ cards, choices, sourceLabel, space, edit }: { cards: CardInfo[]; choices: CloneChoices; sourceLabel: string; space: SpaceCheck | null; edit: (change: (c: CloneChoices) => CloneChoices) => void }) {
  const name = useId();
  const sizeId = useId();
  const { offered, refused } = destinationChoices(cards, choices.source);
  const destination = cloneDestination(choices);
  const picked = offered.find((c) => c.id === choices.destCardId);
  return (
    <section className="clone-step" aria-labelledby="clone-step-title">
      <h2 id="clone-step-title">{t("clone.step.to")}</h2>
      <p className="clone-line">{t("clone.dest.line", { source: sourceLabel })}</p>
      <div className="segmented" role="group" aria-label={t("clone.dest.mode")}>
        <button type="button" aria-pressed={choices.destMode === "card"} onClick={() => edit((c) => ({ ...c, destMode: "card" }))}>
          {t("clone.dest.mode.card")}
        </button>
        <button type="button" aria-pressed={choices.destMode === "size"} onClick={() => edit((c) => ({ ...c, destMode: "size" }))}>
          {t("clone.dest.mode.size")}
        </button>
      </div>
      {choices.destMode === "card" ? (
        <>
          {offered.length === 0 ? <p className="clone-line">{t("clone.dest.card.none")}</p> : null}
          <ul className="clone-cards" role="radiogroup" aria-label={t("clone.dest.card.label")}>
            {offered.map((c) => (
              <CardRow key={c.id} card={c} name={name} checked={choices.destCardId === c.id} onPick={() => edit((x) => ({ ...x, destCardId: c.id }))} />
            ))}
            {refused.map((c) => (
              <CardRow key={c.id} card={c} name={name} checked={false} disabled tag={t("clone.dest.main")} onPick={() => undefined} />
            ))}
          </ul>
          {picked ? (
            <p className="clone-erase" role="note">
              <TriangleAlert size={16} aria-hidden="true" /> {t("clone.dest.erase", { name: picked.label, size: formatBytes(picked.sizeBytes) })}
            </p>
          ) : null}
        </>
      ) : (
        <div className="clone-size">
          <label htmlFor={sizeId}>{t("clone.dest.size.label")}</label>
          <input id={sizeId} type="number" inputMode="numeric" min={1} max={2000} step={1} value={choices.destGb ?? ""} aria-invalid={destination.kind === "none"} onChange={(e) => edit((c) => ({ ...c, destGb: e.target.value === "" ? null : Number(e.target.value) }))} />
          <div className="segmented" role="group" aria-label={t("clone.dest.size.group")}>
            {PRESETS_GB.map((gb) => (
              <button key={gb} type="button" aria-pressed={choices.destGb === gb} onClick={() => edit((c) => ({ ...c, destGb: gb }))}>
                {t("clone.dest.size.preset", { gb })}
              </button>
            ))}
          </div>
          <p className="clone-facts">{destination.kind === "none" ? t("clone.dest.size.invalid") : t("clone.dest.size.hint")}</p>
        </div>
      )}
      {destination.kind !== "none" ? (space ? <SpaceCheckBar check={space} variant="clone" /> : <p className="clone-facts">{t("clone.space.checking")}</p>) : null}
    </section>
  );
}
