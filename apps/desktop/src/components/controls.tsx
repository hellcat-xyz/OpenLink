import { useId, type ReactNode } from "react";
import { Switch as RadixSwitch, ToggleGroup } from "radix-ui";
import type { IconSvgElement } from "@hugeicons/react";
import { Icon } from "./primitives";

export function Switch({
  checked,
  onCheckedChange,
  disabled,
  id,
  "aria-labelledby": labelledBy,
  "aria-describedby": describedBy,
}: {
  checked: boolean;
  onCheckedChange: (value: boolean) => void;
  disabled?: boolean;
  id?: string;
  "aria-labelledby"?: string;
  "aria-describedby"?: string;
}) {
  return (
    <RadixSwitch.Root
      id={id}
      className="switch"
      checked={checked}
      onCheckedChange={onCheckedChange}
      disabled={disabled}
      aria-labelledby={labelledBy}
      aria-describedby={describedBy}
    >
      <RadixSwitch.Thumb className="switch-thumb" />
    </RadixSwitch.Root>
  );
}

export interface SegmentOption<T extends string> {
  value: T;
  label: string;
  icon?: IconSvgElement;
}

/** Single-choice segmented control; arrow keys move between options. */
export function SegmentedControl<T extends string>({
  value,
  options,
  onValueChange,
  label,
}: {
  value: T;
  options: SegmentOption<T>[];
  onValueChange: (value: T) => void;
  label: string;
}) {
  return (
    <ToggleGroup.Root
      type="single"
      className="segmented"
      value={value}
      aria-label={label}
      onValueChange={(next) => {
        // Radix allows deselecting; a segmented control always has a value.
        if (next) onValueChange(next as T);
      }}
    >
      {options.map((option) => (
        <ToggleGroup.Item key={option.value} value={option.value} className="segment">
          {option.icon ? <Icon icon={option.icon} size={14} /> : null}
          <span>{option.label}</span>
        </ToggleGroup.Item>
      ))}
    </ToggleGroup.Root>
  );
}

/** A titled group of settings rows. */
export function SettingsGroup({
  title,
  description,
  children,
}: {
  title?: string;
  description?: string;
  children: ReactNode;
}) {
  const id = useId();
  return (
    <section className="settings-group" aria-labelledby={title ? id : undefined}>
      {title ? (
        <header className="settings-group-header">
          <h2 id={id}>{title}</h2>
          {description ? <p>{description}</p> : null}
        </header>
      ) : null}
      <div className="settings-group-body">{children}</div>
    </section>
  );
}

/** One setting: label and description on the left, control on the right. */
export function SettingsRow({
  label,
  description,
  control,
  htmlFor,
  labelId,
  descriptionId,
}: {
  label: ReactNode;
  description?: ReactNode;
  control?: ReactNode;
  htmlFor?: string;
  labelId?: string;
  descriptionId?: string;
}) {
  return (
    <div className="settings-row">
      <div className="settings-row-text">
        {htmlFor ? (
          <label htmlFor={htmlFor} id={labelId} className="settings-row-label">
            {label}
          </label>
        ) : (
          <span id={labelId} className="settings-row-label">
            {label}
          </span>
        )}
        {description ? (
          <span id={descriptionId} className="settings-row-description">
            {description}
          </span>
        ) : null}
      </div>
      {control ? <div className="settings-row-control">{control}</div> : null}
    </div>
  );
}

export function EmptyState({
  icon,
  title,
  description,
  actions,
}: {
  icon: IconSvgElement;
  title: string;
  description: ReactNode;
  actions?: ReactNode;
}) {
  return (
    <div className="empty-state">
      <div className="empty-state-icon">
        <Icon icon={icon} size={20} />
      </div>
      <h2 className="empty-state-title">{title}</h2>
      <p className="empty-state-description">{description}</p>
      {actions ? <div className="empty-state-actions">{actions}</div> : null}
    </div>
  );
}

export function Notice({
  tone,
  icon,
  title,
  children,
  action,
}: {
  tone: "warning" | "danger" | "info";
  icon: IconSvgElement;
  title: string;
  children?: ReactNode;
  action?: ReactNode;
}) {
  return (
    <div className={`notice notice-${tone}`} role={tone === "info" ? "status" : "alert"}>
      <Icon icon={icon} size={16} className="notice-icon" />
      <div className="notice-text">
        <strong>{title}</strong>
        {children ? <span>{children}</span> : null}
      </div>
      {action ? <div className="notice-action">{action}</div> : null}
    </div>
  );
}
