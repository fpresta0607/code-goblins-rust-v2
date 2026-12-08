import type { ButtonHTMLAttributes } from "react";
import { Icon } from "../Icon";
import { joinClasses } from "./join-classes";
import { NavRow } from "./nav-row";

type CommandCenterButtonProps = Omit<ButtonHTMLAttributes<HTMLButtonElement>, "type" | "className" | "children"> & {
  count: number;
  isCollapsed?: boolean;
};

export function CommandCenterButton({ count, isCollapsed = false, ...buttonProps }: CommandCenterButtonProps) {
  if (count === 0) return <NavRow icon="inbox" label="Command Center" isCollapsed={isCollapsed} {...buttonProps} />;
  return (
    <button
      type="button"
      data-keycap=""
      {...buttonProps}
      aria-label={`Command Center, ${count} waiting`}
      title={isCollapsed ? "Command Center" : undefined}
      className={joinClasses(
        "flex items-center gap-3 rounded-control border-2 border-b-4 border-action-edge bg-action font-semibold text-on-action",
        "transition-transform active:translate-y-press active:border-b-2 motion-reduce:transition-none",
        isCollapsed ? "size-control-lg justify-center" : "w-full p-2",
      )}
    >
      <Icon name="inbox" className={isCollapsed ? undefined : "mx-1"} />
      {!isCollapsed && "Command Center"}
      {!isCollapsed && <span className="ml-auto font-display text-lg leading-none">{count}</span>}
    </button>
  );
}
