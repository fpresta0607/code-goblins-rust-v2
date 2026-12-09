import { useEffect, useRef } from "react";
import { markedPieces, shownText, sourceOffset, type TextRange } from "../../plan-notes";
import { joinClasses } from "../join-classes";
import { NoteNumber } from "./note-number";

type PlanTextProps = {
  label: string;
  text: string;
  marks: readonly TextRange[];
  onPick?: (start: number, end: number) => void;
  onTakeNote?: () => void;
  onGoToNote?: (number: number) => void;
};

const refuseEdit = (event: Event) => event.preventDefault();
const LAYER = "whitespace-pre-wrap wrap-break-word text-transparent";

export function PlanText({ label, text, marks, onPick, onTakeNote, onGoToNote }: PlanTextProps) {
  const fieldRef = useRef<HTMLTextAreaElement>(null);
  const pieces = markedPieces(text.trimEnd(), marks);
  const shown = pieces.map(shownText).join("");
  const pick = (field: HTMLTextAreaElement) => onPick?.(sourceOffset(pieces, field.selectionStart), sourceOffset(pieces, field.selectionEnd));

  useEffect(() => {
    const field = fieldRef.current;
    field?.addEventListener("beforeinput", refuseEdit);
    return () => field?.removeEventListener("beforeinput", refuseEdit);
  }, []);

  return (
    <div className="relative">
      <p aria-hidden="true" className={LAYER}>
        {pieces.map((piece, index) =>
          piece.kind === "number" ? (
            shownText(piece)
          ) : piece.depth === 0 ? (
            piece.text
          ) : (
            <mark key={index} className={joinClasses("text-transparent", piece.depth === 1 ? "bg-waiting/30" : "bg-waiting/40")}>
              {piece.text}
            </mark>
          ),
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
      {marks.length > 0 && (
        <p className={joinClasses("pointer-events-none absolute inset-0", LAYER)}>
          {pieces.map((piece, index) =>
            piece.kind === "text" ? (
              <span key={index} aria-hidden="true">
                {piece.text}
              </span>
            ) : (
              <span key={index} className="relative">
                <span aria-hidden="true">{shownText(piece)}</span>
                <NoteNumber
                  number={piece.range.number}
                  isFocused={piece.range.isFocused}
                  onPress={piece.range.isWriting || !onGoToNote ? undefined : () => onGoToNote(piece.range.number)}
                  className={joinClasses("pointer-events-auto absolute top-1/2 -translate-y-1/2", piece.range.isWriting ? "left-0" : "left-1/2 -translate-x-1/2")}
                />
              </span>
            ),
          )}
        </p>
      )}
    </div>
  );
}
