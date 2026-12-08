import type { ButtonHTMLAttributes, ReactNode } from "react";
import { Icon, type IconName } from "../Icon";
import { joinClasses } from "./join-classes";

type IconButtonProps = Omit<ButtonHTMLAttributes<HTMLButtonElement>, "type" | "className" | "children" | "aria-label" | "title"> & {
  label: string;
  isSend?: boolean;
  isStrong?: boolean;
  isLarge?: boolean;
} & ({ icon: IconName; mark?: never } | { icon?: never; mark: ReactNode });

export function IconButton({ icon, mark, label, isSend = false, isStrong = false, isLarge = false, ...buttonProps }: IconButtonProps) {
  return (
    <button
      type="button"
      data-keycap={isSend ? "" : undefined}
      {...buttonProps}
      aria-label={label}
      title={label}
      className={joinClasses(
        "grid flex-none place-content-center place-items-center rounded-control disabled:cursor-not-allowed motion-reduce:transition-none",
        isLarge ? "size-control-lg" : "size-control-md",
        isSend
          ? "border-2 border-b-4 border-action-edge bg-action text-on-action transition-transform active:translate-y-press active:border-b-2 disabled:border-transparent disabled:bg-tint disabled:text-muted"
          : joinClasses("transition-colors hover:bg-tint hover:text-text disabled:opacity-50", isStrong ? "text-text" : "text-muted"),
      )}
    >
      {icon ? <Icon name={icon} className={isLarge ? "size-icon-lg" : undefined} /> : mark}
    </button>
  );
}
