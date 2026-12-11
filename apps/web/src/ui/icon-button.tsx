import type { ButtonHTMLAttributes, ReactNode, Ref } from "react";
import { Icon, type IconName } from "../Icon";
import { joinClasses } from "./join-classes";

type IconButtonProps = Omit<ButtonHTMLAttributes<HTMLButtonElement>, "type" | "className" | "children" | "aria-label" | "title"> & {
  label: string;
  ref?: Ref<HTMLButtonElement>;
  isStrong?: boolean;
  isLarge?: boolean;
} & ({ icon: IconName; mark?: never } | { icon?: never; mark: ReactNode });

export function IconButton({ icon, mark, label, isStrong = false, isLarge = false, ...buttonProps }: IconButtonProps) {
  return (
    <button
      type="button"
      {...buttonProps}
      aria-label={label}
      title={label}
      className={joinClasses(
        "grid flex-none place-content-center place-items-center rounded-control transition-colors hover:bg-tint hover:text-text aria-pressed:bg-tint disabled:cursor-not-allowed disabled:opacity-50 aria-disabled:cursor-not-allowed aria-disabled:opacity-50 motion-reduce:transition-none",
        isLarge ? "size-control-lg" : "size-control-md",
        isStrong ? "text-text" : "text-muted",
      )}
    >
      {icon ? <Icon name={icon} className={isLarge ? "size-icon-lg" : undefined} /> : mark}
    </button>
  );
}
