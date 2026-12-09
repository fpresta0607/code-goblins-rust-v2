import { Icon, type IconName } from "../Icon";

type TextFieldProps = {
  icon: IconName;
  label: string;
  placeholder?: string;
  maxLength?: number;
  autoFocus?: boolean;
  value: string;
  onChange: (value: string) => void;
  onEnter?: () => void;
  onEscape?: () => void;
};

export function TextField({ icon, label, placeholder = label, maxLength, autoFocus, value, onChange, onEnter, onEscape }: TextFieldProps) {
  return (
    <div className="field-frame flex h-control-lg items-center gap-2 rounded-control bg-sunk px-3 text-muted">
      <Icon name={icon} className="flex-none" />
      <input
        aria-label={label}
        placeholder={placeholder}
        maxLength={maxLength}
        autoFocus={autoFocus}
        value={value}
        autoComplete="off"
        spellCheck={false}
        onChange={(event) => onChange(event.target.value)}
        onKeyDown={(event) => {
          const press = event.key === "Enter" ? onEnter : event.key === "Escape" ? onEscape : undefined;
          if (!press) return;
          event.preventDefault();
          press();
        }}
        className="min-w-0 flex-1 text-text placeholder:text-muted"
      />
    </div>
  );
}
