import type { Ref } from "react";
import { Icon, type IconName } from "../Icon";

type TextFieldProps = {
  ref?: Ref<HTMLInputElement>;
  icon: IconName;
  label: string;
  placeholder?: string;
  maxLength?: number;
  autoFocus?: boolean;
  value: string;
  onChange: (value: string) => void;
  onEnter?: () => void;
};

export function TextField({ ref, icon, label, placeholder = label, maxLength, autoFocus, value, onChange, onEnter }: TextFieldProps) {
  return (
    <div className="field-frame flex h-control-lg items-center gap-2 rounded-control bg-sunk px-3 text-muted">
      <Icon name={icon} className="flex-none" />
      <input
        ref={ref}
        aria-label={label}
        placeholder={placeholder}
        maxLength={maxLength}
        autoFocus={autoFocus}
        value={value}
        autoComplete="off"
        spellCheck={false}
        onChange={(event) => onChange(event.target.value)}
        onKeyDown={(event) => {
          if (event.key !== "Enter" || !onEnter) return;
          event.preventDefault();
          onEnter();
        }}
        className="min-w-0 flex-1 text-text placeholder:text-muted"
      />
    </div>
  );
}
