// ./src/components/shell/PageBar.tsx
/**
 * The bar at the top of every page: the page's title, one line that says what it is about, a place for what you switch between (the Games views) and a
 * place on the right for the page's actions. Inside the application frame it is drawn into the fixed bar above the scrolling content (a portal), so
 * the title and the main button never scroll away and sit in the same place on every page; on its own (a screen in a test) it is drawn where it is written.
 * It holds the page's one h1; a screen inside a workspace that already has one uses a section head instead (see `ScreenHead`).
 */
import { createPortal } from "react-dom";
import type { ReactNode } from "react";
import { useShellSlots } from "./ShellSlots";

export interface PageBarProps {
  title: string;
  /** One line about the page or the card it is about (it is cut with an ellipsis, never wrapped, and the full text is its tooltip). */
  context?: ReactNode;
  /** What you switch between on this page (a segmented control); sits beside the title. */
  views?: ReactNode;
  /** The page's actions, right aligned. The page's one primary button goes last. */
  actions?: ReactNode;
}

function plainText(node: ReactNode): string | undefined {
  return typeof node === "string" || typeof node === "number" ? String(node) : undefined;
}

export function PageBar({ title, context, views, actions }: PageBarProps) {
  const { pageBar } = useShellSlots();
  const bar = (
    <header className="page-bar" data-slot={pageBar ? "fixed" : "inline"}>
      <div className="page-bar-copy">
        <h1 className="page-bar-title">{title}</h1>
        {context ? (
          <p className="page-bar-context" title={plainText(context)}>
            {context}
          </p>
        ) : null}
      </div>
      {views ? <div className="page-bar-views">{views}</div> : null}
      {actions ? <div className="page-bar-actions">{actions}</div> : null}
    </header>
  );
  return pageBar ? createPortal(bar, pageBar) : bar;
}
