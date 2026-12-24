// ./src/components/kit/ItemRow.tsx
/**
 * One thing you can look after, as a card: a picture, a name with one line of what it does, the version (or the change "1.12.1 -> 1.12.2"), a status pill and
 * ONE action. On a narrow screen the picture, the name and the action stay on top and the version and the status move under them.
 */
import { createContext, useContext } from "react";
import type { HTMLAttributes, ReactNode } from "react";
import { VersionChip } from "./StatusPill";

export interface ItemRowProps {
  /** The picture tile (`CareIcon`, `PlainIcon` or `GameArt`). */
  art: ReactNode;
  name: string;
  /** One line of what it does or what is the matter. */
  sub?: ReactNode;
  /** A newer version is proven: shown as a chip. */
  change?: { from: string | null; to: string } | null;
  /** Otherwise the version (or a short phrase about it). */
  version?: string;
  status?: ReactNode;
  /** The row's one action. */
  action?: ReactNode;
  /** A line of facts under the sentence ("Newest 1.0.6 · 26 Jan 2026 · GitHub"): one line, cut with the full text in its title. */
  facts?: string | null;
  /** The choosing box at the start of the row (a `TickBox`); the list reserves its room while the person is choosing (`ItemList` `choosing`), a row with none keeps its place. */
  check?: ReactNode;
  /** The row is chosen. */
  chosen?: boolean;
  /** Which way it leans: `update` tints the edge in the accent. */
  lean?: "update" | "quiet";
  /** The sentence under the name is longer than one line (it wraps, up to three lines, instead of being cut). */
  longSub?: boolean;
  /** The action is a longer phrase ("Reinstall the current version"): its column is wide enough for it, so nothing is covered. */
  wideAction?: boolean;
}

/**
 * What a list gives the rows drawn inside it, so a row needs no new props: the keyboard focus, the context menu and the Ctrl- and Shift-click of the native list behaviours
 * (`useListSelection`). A screen wraps a row in this provider; a row drawn anywhere else gets nothing and behaves as before.
 */
export const ItemRowNative = createContext<HTMLAttributes<HTMLLIElement> | null>(null);

export function ItemRow({ art, name, sub, change, version, status, action, facts, check, chosen, lean = "quiet", longSub, wideAction }: ItemRowProps) {
  const native = useContext(ItemRowNative);
  return (
    <li {...native} className="item-row" data-lean={lean} data-long={longSub ? "true" : undefined} data-wide={wideAction ? "true" : undefined} data-chosen={chosen ? "true" : undefined}>
      {check ? <span className="item-check">{check}</span> : null}
      {art}
      <span className="item-main">
        <span className="item-name" title={name}>
          {name}
        </span>
        {sub ? (
          <span className="item-sub" title={typeof sub === "string" ? sub : undefined}>
            {sub}
          </span>
        ) : null}
        {facts ? (
          <span className="item-facts" title={facts}>
            {facts}
          </span>
        ) : null}
      </span>
      <span className="item-meta">{change && change.from ? <VersionChip from={change.from} to={change.to} /> : change ? <span className="item-version num">{change.to}</span> : version ? <span className="item-version num" title={version}>{version}</span> : null}</span>
      <span className="item-status">{status}</span>
      <span className="item-action">{action}</span>
    </li>
  );
}
