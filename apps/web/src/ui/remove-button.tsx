import { useState } from "react";
import { IconButton } from "./icon-button";
import { TextButton } from "./text-button";

/** Removes on the second press: the first turns the icon into the word, and looking away turns it back. */
export function RemoveButton({ label, onRemove }: { label: string; onRemove: () => void }) {
  const [isArmed, setIsArmed] = useState(false);
  if (!isArmed) return <IconButton icon="trash" label={label} onClick={() => setIsArmed(true)} />;
  return (
    <TextButton
      autoFocus
      aria-label={label}
      onBlur={() => setIsArmed(false)}
      onClick={() => {
        setIsArmed(false);
        onRemove();
      }}
    >
      Remove
    </TextButton>
  );
}
