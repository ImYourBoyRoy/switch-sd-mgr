// ./src/components/kit/ItemRow.tsx
/**
 * One thing you can look after, as a card: a picture, a name with one line of what it does, the version (or the change "1.12.1 -> 1.12.2"), a status pill and
 * ONE action. On a narrow screen the picture, the name and the action stay on top and the version and the status move under them.
 */
import type { ReactNode } from "react";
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
  /** Which way it leans: `update` tints the edge in the accent. */
  lean?: "update" | "quiet";
}

export function ItemRow({ art, name, sub, change, version, status, action, lean = "quiet" }: ItemRowProps) {
  return (
    <li className="item-row" data-lean={lean}>
      {art}
      <span className="item-main">
        <span className="item-name">{name}</span>
        {sub ? <span className="item-sub">{sub}</span> : null}
      </span>
      <span className="item-meta">{change && change.from ? <VersionChip from={change.from} to={change.to} /> : change ? <span className="item-version num">{change.to}</span> : version ? <span className="item-version num">{version}</span> : null}</span>
      <span className="item-status">{status}</span>
      <span className="item-action">{action}</span>
    </li>
  );
}
