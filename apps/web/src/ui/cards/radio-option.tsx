import type { ReactNode } from "react";
import { joinClasses } from "../join-classes";

type RadioOptionProps = {
  label: ReactNode;
  isChecked: boolean;
  lead?: ReactNode;
  hint?: string;
  note?: string;
  disabled?: boolean;
  onSelect: () => void;
};

export function RadioOption({ label, isChecked, lead, hint, note, disabled, onSelect }: RadioOptionProps) {
  return (
    <button
      type="button"
      role="radio"
      aria-checked={isChecked}
      disabled={disabled}
      onClick={onSelect}
      className={joinClasses(
        "flex w-full items-center gap-3 rounded-control p-3 text-left transition-colors hover:bg-tint disabled:cursor-not-allowed disabled:hover:bg-transparent motion-reduce:transition-none",
        isChecked && "bg-tint",
      )}
    >
      <span className={joinClasses("grid size-4 flex-none place-items-center rounded-full ring-2 ring-inset", isChecked ? "ring-action" : "ring-muted")}>
        {isChecked && <span className="size-2 rounded-full bg-action" />}
      </span>
      {lead}
      <span>
        {label}
        {hint && <span className="block text-xs text-muted">{hint}</span>}
      </span>
      {note && <span className="ml-auto text-xs text-working">{note}</span>}
    </button>
  );
}
