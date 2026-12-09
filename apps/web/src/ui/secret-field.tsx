import { useRef, useState } from "react";
import { Icon } from "../Icon";
import { GlyphKey } from "./glyph-key";
import { IconButton } from "./icon-button";

type SecretFieldProps = {
  label: string;
  shouldFocus: boolean;
  /** A save is on its way: a second press does nothing. */
  isBusy?: boolean;
  onSubmit: (secret: string) => void;
  onCancel: () => void;
};

/** Where a secret is typed. The value stays in the field itself: it is never held in state,
    written to an attribute or passed anywhere but to onSubmit. */
export function SecretField({ label, shouldFocus, isBusy = false, onSubmit, onCancel }: SecretFieldProps) {
  const inputRef = useRef<HTMLInputElement>(null);
  const [hasValue, setHasValue] = useState(false);
  const submit = () => {
    const secret = inputRef.current?.value ?? "";
    if (secret && !isBusy) onSubmit(secret);
  };
  return (
    <form
      onSubmit={(event) => {
        event.preventDefault();
        submit();
      }}
      className="flex h-control-lg items-center gap-2 rounded-control bg-sunk pr-1 pl-3 text-muted"
    >
      <Icon name="key" className="flex-none" />
      <input
        ref={inputRef}
        type="password"
        autoComplete="off"
        spellCheck={false}
        autoFocus={shouldFocus}
        aria-label={label}
        placeholder={label}
        onInput={(event) => setHasValue(event.currentTarget.value !== "")}
        onKeyDown={(event) => {
          if (event.key === "Escape") onCancel();
        }}
        className="min-w-0 flex-1 text-text placeholder:text-muted"
      />
      <IconButton icon="close" label="Cancel" onClick={onCancel} />
      <GlyphKey glyph="confirm" label="Save" disabled={!hasValue || isBusy} onClick={submit} />
    </form>
  );
}
