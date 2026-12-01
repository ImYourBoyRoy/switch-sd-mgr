// ./src/components/kit/Button.tsx
/**
 * The button hierarchy. Primary is the one filled next step of a section (at most one per section), secondary is outlined, quiet is text that
 * gets a fill on hover, danger is for removing only. Heights are fixed (small 2, normal 2.5, large 3 rem) and a label never wraps: it is a short
 * verb ("Update", "Update all 3"); the long sentence belongs in the text of the panel the button sits in.
 */
import type { ButtonHTMLAttributes, ReactNode } from "react";
import { InlineLoader } from "./Skeletons";

export type ButtonVariant = "primary" | "secondary" | "quiet" | "danger";
export type ButtonSize = "sm" | "md" | "lg";

const CLASS: Record<ButtonVariant, string> = { primary: "btn-primary", secondary: "btn-secondary", quiet: "btn-quiet", danger: "btn-danger" };

export interface ButtonProps extends Omit<ButtonHTMLAttributes<HTMLButtonElement>, "className"> {
  variant?: ButtonVariant;
  size?: ButtonSize;
  /** A 16 px icon before the label. */
  icon?: ReactNode;
  /** Shows the small spinner instead of the icon while something is working (the label stays, so the button keeps its width). */
  busy?: boolean;
}

export function Button({ variant = "secondary", size = "md", icon, busy, type = "button", children, ...rest }: ButtonProps) {
  const sizeClass = size === "lg" ? " btn-lg" : size === "sm" ? " btn-sm" : "";
  return (
    <button type={type} className={`${CLASS[variant]}${sizeClass}`} {...rest}>
      {busy ? <InlineLoader hideLabel size="sm" /> : icon}
      {children}
    </button>
  );
}
