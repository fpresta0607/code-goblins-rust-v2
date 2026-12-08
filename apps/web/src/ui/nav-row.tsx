import type { ButtonHTMLAttributes } from "react";
import { Icon, type IconName } from "../Icon";
import { joinClasses } from "./join-classes";

type NavRowProps = Omit<ButtonHTMLAttributes<HTMLButtonElement>, "type" | "className" | "children" | "aria-label" | "title"> & {
  icon: IconName;
  label: string;
  hint?: string;
  isCollapsed?: boolean;
};

export function NavRow({ icon, label, hint, isCollapsed = false, ...buttonProps }: NavRowProps) {
  return (
    <button
      type="button"
      {...buttonProps}
      aria-label={label}
      title={isCollapsed ? label : undefined}
      className={joinClasses(
        "flex w-full items-center gap-3 rounded-control p-2 text-left transition-colors hover:bg-tint motion-reduce:transition-none",
        isCollapsed && "justify-center px-0 py-1",
      )}
    >
      <Icon name={icon} className="mx-1 text-muted" />
      {!isCollapsed && label}
      {!isCollapsed && hint && <span className="ml-auto text-xs text-muted">{hint}</span>}
    </button>
  );
}
