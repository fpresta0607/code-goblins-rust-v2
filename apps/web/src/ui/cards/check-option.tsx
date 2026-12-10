import type { ReactNode } from "react";
import { CheckSquare } from "../check-square";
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
      <CheckSquare isChecked={isChecked} />
      <span>
        {label}
        {hint && <span className="block text-xs text-muted">{hint}</span>}
      </span>
    </button>
  );
}
