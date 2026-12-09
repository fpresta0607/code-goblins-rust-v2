import { useEffect, useRef } from "react";

type PlanTextProps = {
  label: string;
  text: string;
  mark: { start: number; end: number } | null;
  onPick?: (start: number, end: number) => void;
  onTakeNote?: () => void;
};

const refuseEdit = (event: Event) => event.preventDefault();

export function PlanText({ label, text, mark, onPick, onTakeNote }: PlanTextProps) {
  const fieldRef = useRef<HTMLTextAreaElement>(null);
  const shown = text.trimEnd();
  const pick = (field: HTMLTextAreaElement) => onPick?.(field.selectionStart, field.selectionEnd);

  useEffect(() => {
    const field = fieldRef.current;
    field?.addEventListener("beforeinput", refuseEdit);
    return () => field?.removeEventListener("beforeinput", refuseEdit);
  }, []);

  return (
    <div className="relative">
      <p aria-hidden="true" className="whitespace-pre-wrap wrap-break-word text-transparent">
        {mark ? (
          <>
            {shown.slice(0, mark.start)}
            <mark className="bg-waiting/30 text-transparent">{shown.slice(mark.start, mark.end)}</mark>
            {shown.slice(mark.end)}
          </>
        ) : (
          shown
        )}
      </p>
      <textarea
        ref={fieldRef}
        aria-label={label}
        aria-readonly="true"
        inputMode="none"
        value={shown}
        spellCheck={false}
        onChange={() => undefined}
        onSelect={(event) => pick(event.currentTarget)}
        onPointerUp={(event) => {
          const field = event.currentTarget;
          pick(field);
          if (event.pointerType === "mouse" && field.selectionStart !== field.selectionEnd) onTakeNote?.();
        }}
        onKeyDown={(event) => {
          if (event.key !== "Enter" || !onTakeNote) return;
          event.preventDefault();
          onTakeNote();
        }}
        className="absolute inset-0 size-full resize-none overflow-hidden bg-transparent text-text"
      />
    </div>
  );
}
