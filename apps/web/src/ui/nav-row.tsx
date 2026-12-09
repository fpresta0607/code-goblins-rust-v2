import type { ButtonHTMLAttributes } from "react";
import { Icon, type IconName } from "../Icon";
import { joinClasses } from "./join-classes";

type NavRowProps = Omit<ButtonHTMLAttributes<HTMLButtonElement>, "type" | "className" | "children" | "aria-label" | "title"> & {
  icon: IconName;
  label: string;
  hint?: string;
  tone?: "muted" | "waiting" | "danger";
  isCollapsed?: boolean;
};

const ICON_TONES = { muted: "text-muted", waiting: "text-waiting", danger: "text-danger" } as const;

export function NavRow({ icon, label, hint, tone = "muted", isCollapsed = false, ...buttonProps }: NavRowProps) {
  return (
    <button
      type="button"
      {...buttonProps}
      aria-label={label}
      title={isCollapsed ? label : undefined}
      className={joinClasses(
        "flex w-full items-center gap-3 rounded-control p-2 text-left transition-colors hover:bg-tint disabled:cursor-not-allowed disabled:opacity-50 disabled:hover:bg-transparent motion-reduce:transition-none",
        tone === "danger" && "text-danger",
        isCollapsed && "justify-center px-0 py-1",
      )}
    >
      <Icon name={icon} className={joinClasses("mx-1", ICON_TONES[tone])} />
      {!isCollapsed && label}
      {!isCollapsed && hint && <span className="ml-auto text-xs text-muted">{hint}</span>}
    </button>
  );
}
