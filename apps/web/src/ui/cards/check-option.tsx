import type { ReactNode } from "react";
import { Icon } from "../../Icon";
import { joinClasses } from "../join-classes";

type CheckOptionProps = {
  label: ReactNode;
  hint?: string;
  isChecked: boolean;
  onToggle: () => void;
};

export function CheckOption({ label, hint, isChecked, onToggle }: CheckOptionProps) {
  return (
    <button
      type="button"
      role="checkbox"
      aria-checked={isChecked}
      onClick={onToggle}
      className={joinClasses(
        "flex w-full items-center gap-3 rounded-control p-3 text-left transition-colors hover:bg-tint motion-reduce:transition-none",
        isChecked && "bg-tint",
      )}
    >
      <span
        className={joinClasses(
          "grid size-4 flex-none place-items-center ring-2 ring-inset",
          isChecked ? "bg-action text-on-action ring-action" : "ring-muted",
        )}
      >
        {isChecked && <Icon name="check" className="size-3 stroke-3" />}
      </span>
      <span>
        {label}
        {hint && <span className="block text-xs text-muted">{hint}</span>}
      </span>
    </button>
  );
}
