// ./src/views/boot/BootChange.tsx
/**
 * The panel that carries one change of the boot menu from plan to result, the same shape as every other change to a card: "Before you confirm" (the
 * sentence, what will change, the menu afterwards, what stays exactly as it is, warnings and refusals in three parts, and that Undo is available),
 * the work with real steps, "After: done and checked" (the card read back, an Undo) and the three-part error. The engine decides everything; this
 * only shows it. While the file is being written the panel cannot be closed by accident.
 */
import { CheckCircle2, Eye, ShieldCheck } from "lucide-react";
import { t } from "../../i18n";
import type { BootApplyView, BootNote, BootPlan, BootStatus } from "../../api/bootTypes";
import { Button, Disclosure, Drawer, JobProgress, LoadingPanel, StatusPill, UndoBar } from "../../components/kit";
import { CareError } from "../care/CareChange";
import type { BootChangeControls } from "./useBootMenu";

function Notes({ title, notes, tone }: { title: string; notes: BootNote[]; tone: "danger" | "warn" }) {
  if (notes.length === 0) return null;
  return (
    <div className="plan-notes" data-tone={tone} role={tone === "danger" ? "alert" : undefined}>
      <h3>{title}</h3>
      <ul>
        {notes.map((n) => (
          <li key={`${n.code}-${n.entry ?? ""}`}>
            <span className="care-note-what">{n.what_happened}</span> {n.still_safe} <span className="care-note-todo">{n.what_to_do}</span>
          </li>
        ))}
      </ul>
    </div>
  );
}

/** The menu as a short numbered list: the name, what it starts, and which one starts by itself. */
function MenuList({ entries, label }: { entries: Array<{ position: number; name: string; kind_words: string; is_default: boolean }>; label: string }) {
  return (
    <ol className="boot-after" aria-label={label}>
      {entries.map((e) => (
        <li key={`${e.position}-${e.name}`}>
          <span className="care-after-main">
            <span className="care-name">{e.name}</span>
            <span className="care-sub">{e.kind_words}</span>
          </span>
          {e.is_default ? <StatusPill tone="good">{t("boot.pill.default")}</StatusPill> : null}
        </li>
      ))}
    </ol>
  );
}

function Review({ plan, confirmLabel, danger, onConfirm, onBack }: { plan: BootPlan; confirmLabel: string; danger: boolean; onConfirm: () => void; onBack: () => void }) {
  const blocked = plan.refusals.length > 0;
  const quiet = plan.nothing_to_do && !blocked;
  return (
    <section className="plan-review boot-review" aria-labelledby="boot-plan-headline">
      <p className="plan-eyebrow">
        <StatusPill tone="neutral" icon={<Eye size={14} strokeWidth={2.5} aria-hidden="true" />}>
          {t("plan.eyebrow")}
        </StatusPill>
        <span>{t("plan.eyebrow.note")}</span>
      </p>
      <h2 className="plan-headline" id="boot-plan-headline">
        {blocked ? t("boot.plan.blocked") : plan.sentence}
      </h2>
      {plan.changes.length > 0 && !blocked ? (
        <div className="boot-block">
          <h3>{t("boot.plan.changes")}</h3>
          <ul className="boot-changes">
            {plan.changes.map((c) => (
              <li key={`${c.kind}-${c.text}`}>{c.text}</li>
            ))}
          </ul>
        </div>
      ) : null}
      {plan.entries_after.length > 0 && !blocked && !quiet ? (
        <div className="boot-block">
          <h3>{t("boot.plan.after")}</h3>
          <MenuList entries={plan.entries_after} label={t("boot.plan.after")} />
        </div>
      ) : null}
      <Notes title={t("plan.blocked.title")} notes={plan.refusals} tone="danger" />
      <Notes title={t("plan.warnings.title")} notes={plan.warnings} tone="warn" />
      {!blocked && !quiet ? (
        <p className="plan-reassure">
          <ShieldCheck size={18} aria-hidden="true" /> {plan.kept} {plan.undo}
        </p>
      ) : null}
      {plan.files.length > 0 ? (
        <Disclosure>
          <pre className="details-box">
            {plan.files.map((f) => t("boot.plan.file", { path: f.path, kept: f.lines.kept, removed: f.lines.removed, added: f.lines.added, before: (f.old?.sha256 ?? "new file").slice(0, 12), after: f.new.sha256.slice(0, 12) })).join("\n")}
          </pre>
        </Disclosure>
      ) : null}
      <div className="wizard-footer">
        <Button size="lg" onClick={onBack}>
          {t("plan.back")}
        </Button>
        {blocked || quiet ? null : (
          <Button variant={danger ? "danger" : "primary"} size="lg" icon={<CheckCircle2 size={18} aria-hidden="true" />} onClick={onConfirm}>
            {confirmLabel}
          </Button>
        )}
      </div>
    </section>
  );
}

function Result({ applied, onUndo, onClose }: { applied: BootApplyView; onUndo: () => void; onClose: () => void }) {
  const v = applied.verified;
  const status: BootStatus = applied.status;
  const checked = v.ok && v.unknown_content_preserved;
  return (
    <section className="care-result" aria-labelledby="boot-result-title">
      <StatusPill tone={checked ? "good" : "warn"}>{t(checked ? "care.done.eyebrow" : "care.done.eyebrow.differs")}</StatusPill>
      <h2 className="plan-headline" id="boot-result-title">
        {t(checked ? "boot.done.headline" : "boot.done.headline.differs")}
      </h2>
      <MenuList entries={status.entries} label={t("boot.plan.after")} />
      <p>{checked ? t("boot.done.checked", { kept: v.lines_kept, changed: v.lines_changed }) : applied.summary}</p>
      <UndoBar message={t("boot.done.undoMessage")} onUndo={onUndo} onDismiss={onClose} />
      <p className="job-note">{t("care.done.undoKept")}</p>
      <p className="care-eject">{t("boot.done.console")}</p>
      <Button variant="primary" size="lg" onClick={onClose}>
        {t("common.done")}
      </Button>
    </section>
  );
}

export function BootChange({ flow, cardName, danger }: { flow: BootChangeControls; cardName: string; /** The change removes something: its confirm button is the red one. */ danger: (action: string) => boolean }) {
  const { state, progress } = flow;
  if (state.phase === "idle") return null;
  const working = state.phase === "working" || state.phase === "undoing";
  const steps = [t("boot.work.save"), t("boot.work.write"), t("boot.work.check")];
  return (
    <Drawer label={state.phase === "undone" ? t("care.undo.title") : state.label} onClose={flow.close} locked={working}>
      {state.phase === "planning" ? <LoadingPanel scene="stages" title={t("boot.planning")} /> : null}
      {state.phase === "review" ? <Review plan={state.plan} confirmLabel={state.confirm} danger={danger(state.change.action)} onConfirm={flow.confirm} onBack={flow.close} /> : null}
      {state.phase === "working" ? <JobProgress title={t("boot.work.title", { name: cardName })} progress={progress} steps={steps} /> : null}
      {state.phase === "undoing" ? <JobProgress title={t("care.undo.title")} progress={progress} /> : null}
      {state.phase === "done" ? <Result applied={state.applied} onUndo={() => flow.undo(state.applied.undo_id, state.label, state.applied)} onClose={flow.close} /> : null}
      {state.phase === "undone" ? (
        <section className="care-result" aria-labelledby="boot-undone-title">
          <h2 className="plan-headline" id="boot-undone-title">
            {t("boot.undo.done")}
          </h2>
          <p>{t("boot.undo.done.detail")}</p>
          <Button variant="primary" size="lg" onClick={flow.close}>
            {t("common.done")}
          </Button>
        </section>
      ) : null}
      {state.phase === "error" ? (
        <>
          <CareError error={state.error} onRetry={state.error.kind === "protected" ? undefined : flow.retry} />
          <Button onClick={flow.close}>{t("plan.back")}</Button>
        </>
      ) : null}
    </Drawer>
  );
}
