import { forwardRef, type ButtonHTMLAttributes, type ReactNode } from "react";
import { HugeiconsIcon, type IconSvgElement } from "@hugeicons/react";
import { Tooltip as RadixTooltip } from "radix-ui";

/** A Hugeicons stroke-rounded icon at interface size. */
export function Icon({
  icon,
  size = 16,
  className,
}: {
  icon: IconSvgElement;
  size?: number;
  className?: string;
}) {
  return (
    <HugeiconsIcon
      icon={icon}
      size={size}
      strokeWidth={1.6}
      className={className}
      aria-hidden="true"
      focusable="false"
    />
  );
}

type ButtonVariant = "primary" | "secondary" | "ghost" | "danger";

export interface ButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: ButtonVariant;
  size?: "sm" | "md";
  icon?: IconSvgElement;
  loading?: boolean;
  shortcut?: string[];
}

export const Button = forwardRef<HTMLButtonElement, ButtonProps>(function Button(
  {
    variant = "secondary",
    size = "md",
    icon,
    loading = false,
    shortcut,
    disabled,
    children,
    className,
    type = "button",
    ...rest
  },
  ref,
) {
  return (
    <button
      ref={ref}
      type={type}
      className={`btn btn-${variant} btn-${size}${className ? ` ${className}` : ""}`}
      disabled={disabled || loading}
      aria-busy={loading || undefined}
      {...rest}
    >
      {loading ? <Spinner size={14} /> : icon ? <Icon icon={icon} size={15} /> : null}
      {children ? <span className="btn-label">{children}</span> : null}
      {shortcut ? <Kbd keys={shortcut} subtle /> : null}
    </button>
  );
});

export interface IconButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  icon: IconSvgElement;
  label: string;
  shortcut?: string[];
  size?: "sm" | "md";
}

/** A square button with an accessible label shown as a tooltip. */
export const IconButton = forwardRef<HTMLButtonElement, IconButtonProps>(function IconButton(
  { icon, label, shortcut, size = "md", className, type = "button", ...rest },
  ref,
) {
  return (
    <Tooltip label={label} shortcut={shortcut}>
      <button
        ref={ref}
        type={type}
        aria-label={label}
        className={`icon-btn icon-btn-${size}${className ? ` ${className}` : ""}`}
        {...rest}
      >
        <Icon icon={icon} size={size === "sm" ? 14 : 16} />
      </button>
    </Tooltip>
  );
});

/** Keyboard shortcut hint, e.g. ["Ctrl", "K"]. */
export function Kbd({ keys, subtle = false }: { keys: string[]; subtle?: boolean }) {
  return (
    <span className={`kbd-group${subtle ? " kbd-subtle" : ""}`} aria-hidden="true">
      {keys.map((key) => (
        <kbd key={key} className="kbd">
          {key}
        </kbd>
      ))}
    </span>
  );
}

export function Tooltip({
  label,
  shortcut,
  side = "bottom",
  children,
}: {
  label: string;
  shortcut?: string[] | undefined;
  side?: "top" | "bottom" | "left" | "right";
  children: ReactNode;
}) {
  return (
    <RadixTooltip.Root>
      <RadixTooltip.Trigger asChild>{children}</RadixTooltip.Trigger>
      <RadixTooltip.Portal>
        <RadixTooltip.Content className="tooltip" side={side} sideOffset={6} collisionPadding={8}>
          <span>{label}</span>
          {shortcut ? <Kbd keys={shortcut} subtle /> : null}
        </RadixTooltip.Content>
      </RadixTooltip.Portal>
    </RadixTooltip.Root>
  );
}

export function Spinner({ size = 16, label }: { size?: number; label?: string }) {
  return (
    <span
      className="spinner"
      style={{ width: size, height: size }}
      role={label ? "status" : undefined}
      aria-label={label}
      aria-hidden={label ? undefined : true}
    />
  );
}

export type StatusTone = "success" | "warning" | "danger" | "neutral" | "accent";

export function StatusDot({ tone, pulse = false }: { tone: StatusTone; pulse?: boolean }) {
  return <span className={`status-dot tone-${tone}${pulse ? " pulse" : ""}`} aria-hidden="true" />;
}
