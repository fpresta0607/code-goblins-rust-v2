import type { ButtonHTMLAttributes, ReactNode, Ref } from "react";
import { Icon, type IconName } from "../Icon";
import { joinClasses } from "./join-classes";

type KeycapProps = Omit<ButtonHTMLAttributes<HTMLButtonElement>, "type" | "className" | "children"> & {
  children: ReactNode;
  icon?: IconName;
  count?: number;
  isLarge?: boolean;
  ref?: Ref<HTMLButtonElement>;
};

export function Keycap({ children, icon, count, isLarge = false, ...buttonProps }: KeycapProps) {
  return (
    <button
      type="button"
      data-keycap=""
      {...buttonProps}
      className={joinClasses(
        "inline-flex flex-none items-center gap-2 rounded-control border-2 border-b-4 border-action-edge bg-action px-4 py-1 font-semibold text-on-action",
        "transition-transform active:translate-y-press active:border-b-2 disabled:cursor-not-allowed disabled:opacity-50 motion-reduce:transition-none",
        isLarge && "h-control-lg text-md",
      )}
    >
      {icon && <Icon name={icon} />}
      {children}
      {count !== undefined && <span className="font-display text-lg leading-none">{count}</span>}
    </button>
  );
}
