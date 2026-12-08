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
      {...buttonProps}
      aria-label={label}
      title={label}
      className={joinClasses(
        "grid flex-none place-items-center rounded-control transition-colors disabled:cursor-not-allowed disabled:opacity-50 motion-reduce:transition-none",
        isLarge ? "size-control-lg" : "size-control-md",
        isSend ? "bg-action text-on-action" : joinClasses("hover:bg-tint hover:text-text", isStrong ? "text-text" : "text-muted"),
      )}
    >
      {icon ? <Icon name={icon} className={isLarge ? "size-icon-lg" : undefined} /> : mark}
    </button>
  );
}
