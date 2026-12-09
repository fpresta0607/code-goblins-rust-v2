import { useEffect, useRef, useState } from "react";
import { Icon } from "../../Icon";
import { Goblin } from "../goblin";
import { StateLine } from "../state-line";
import { TextButton } from "../text-button";
import { NoteField } from "./note-field";
import type { ReportGoblin } from "./report-row";

export type DecisionLine = { seq: number; question: string; detail: string; options: readonly string[]; evidence: string; changedTo: string | null; goblin: ReportGoblin };

type DecisionRowProps = {
  decision: DecisionLine;
  changed: string | undefined;
  isBusy: boolean;
  failure: string;
  onChange: (text: string) => void;
};

export function DecisionRow({ decision, changed, isBusy, failure, onChange }: DecisionRowProps) {
  const [draft, setDraft] = useState<string | null>(null);
  const rowRef = useRef<HTMLLIElement>(null);
  const changeRef = useRef<HTMLButtonElement>(null);
  const wasWriting = useRef(false);
  const isChanged = changed !== undefined;
  const isWriting = draft !== null && !isChanged;

  useEffect(() => {
    if (isWriting && !wasWriting.current) rowRef.current?.querySelector("input")?.focus();
    if (!isWriting && wasWriting.current) (isChanged ? rowRef.current : changeRef.current)?.focus();
    wasWriting.current = isWriting;
  }, [isWriting, isChanged]);

  const send = () => {
    const text = draft?.trim();
    if (text && !isBusy) onChange(text);
  };

  return (
    <li ref={rowRef} tabIndex={-1} className="flex items-start gap-3">
      <Icon name={isChanged ? "edit" : "moon"} className="mt-1 flex-none text-muted" />
      <Goblin persona={decision.goblin.persona} state="idle" size="sm" />
      <div className="grid min-w-0 flex-1 gap-2">
        <span>
          <span className="block leading-snug font-semibold wrap-anywhere">{decision.question}</span>
          <span className="block text-xs text-muted wrap-anywhere">{isChanged ? `Changed: ${changed}` : decision.detail}</span>
        </span>
        {isWriting && (
          <>
            <span className="text-xs text-muted wrap-anywhere">Weighed {decision.options.join(", ")}</span>
            {decision.evidence && <span className="text-xs text-muted wrap-anywhere">{decision.evidence}</span>}
            <NoteField label="Your change" draft={draft} onDraftChange={setDraft} onSubmit={send} />
            <span className="flex flex-wrap justify-end gap-1">
              <TextButton onClick={() => setDraft(null)}>Cancel</TextButton>
              <TextButton disabled={!draft.trim()} onClick={send}>
                Send
              </TextButton>
            </span>
          </>
        )}
        {failure && <StateLine kind="error" text={failure} />}
      </div>
      {!isChanged && !isWriting && (
        <TextButton ref={changeRef} aria-label={`Change: ${decision.question}`} onClick={() => setDraft("")}>
          Change
        </TextButton>
      )}
    </li>
  );
}
