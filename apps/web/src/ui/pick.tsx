import type { ButtonHTMLAttributes, ReactNode } from "react";
import { joinClasses } from "./join-classes";

type PickProps = Omit<ButtonHTMLAttributes<HTMLButtonElement>, "type" | "className" | "children" | "aria-label" | "title" | "aria-pressed"> & {
  lead: ReactNode;
  label: string;
  value: string;
  note?: string;
  isLarge?: boolean;
  /** Set on a pick that is one of several choices, to show which are on. */
  isActive?: boolean;
};

export function Pick({ lead, label, value, note, isLarge = false, isActive, ...buttonProps }: PickProps) {
  return (
    <button
      type="button"
      {...buttonProps}
      aria-label={`${label}: ${value}${note ? ` ${note}` : ""}`}
      aria-pressed={isActive}
      title={label}
      className={joinClasses(
        "inline-flex flex-none items-center gap-2 rounded-control font-medium whitespace-nowrap transition-colors hover:bg-tint disabled:cursor-not-allowed disabled:opacity-50 motion-reduce:transition-none",
        isLarge ? "h-control-lg px-3 text-md" : "h-control-md px-2",
        isActive && "bg-tint",
      )}
    >
      {lead}
      {value}
      {note && <span className="font-normal text-muted">{note}</span>}
    </button>
  );
}
