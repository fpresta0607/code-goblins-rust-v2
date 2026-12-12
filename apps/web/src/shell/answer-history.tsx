import { useState } from "react";
import { questionCopy } from "../decision-queue";
import { Keycap } from "../ui/keycap";
import { TextButton } from "../ui/text-button";
import { memberForChat, nameOrRole } from "./crew-model";
import { projectTitle } from "./decision-copy";
import { useShell } from "./shell-context";
import { StatusLine } from "./status-line";

export function AnswerHistory() {
  const { decisions, crewSources } = useShell();
  const [draft, setDraft] = useState<{ id: string; revision: number; text: string } | null>(null);
  return (
    <section aria-label="Answer history" className="grid gap-4 overflow-auto px-6 pb-6">
      <h3 className="text-lg font-semibold">Answer history</h3>
      {decisions.history.map((question) => {
        const id = `history:${question.project_id}:${question.id}`;
        const answer = question.answer?.kind === "annotated" ? question.answer.decision : question.answer;
        const original = answer?.kind === "choice" ? question.choices[answer.index] : answer?.kind === "custom" ? answer.text : "Skipped";
        const corrections = question.corrections ?? [];
        const revision = corrections.at(-1)?.revision ?? 1;
        const author = question.chat_id && memberForChat(question.chat_id, crewSources);
        return (
          <article key={id} className="grid min-w-0 gap-2 border-b border-divider pb-4 wrap-anywhere">
            <span className="text-sm text-muted">{author ? nameOrRole(author) : projectTitle(question.project_id, crewSources)}</span>
            <p className="font-semibold">{questionCopy(question.prompt).question}</p>
            <p>{original}</p>
            {corrections.map((change) => <p key={change.revision}>Correction {change.revision - 1}: {change.text}</p>)}
            {draft?.id === id ? (
              <>
                <textarea autoFocus aria-label="Correction" className="rounded-control bg-sunk p-3" value={draft.text} onChange={(event) => setDraft({ ...draft, text: event.target.value })} />
                {draft.revision !== revision && <StatusLine tone="danger" text="The answer changed" />}
                <div className="flex justify-end gap-2">
                  <TextButton disabled={decisions.busyId !== null} onClick={() => setDraft(null)}>Cancel</TextButton>
                  <Keycap
                    icon="send"
                    disabled={decisions.busyId !== null || draft.revision !== revision || !draft.text.trim()}
                    onClick={async () => {
                      if (await decisions.correctAnswer(id, question, draft.revision, draft.text.trim())) setDraft(null);
                    }}
                  >
                    Send correction
                  </Keycap>
                </div>
                {decisions.failure?.id === id && <StatusLine tone="danger" text={decisions.failure.message} />}
              </>
            ) : (
              <div className="justify-self-end">
                <TextButton disabled={draft !== null} onClick={() => setDraft({ id, revision, text: "" })}>Correct</TextButton>
              </div>
            )}
          </article>
        );
      })}
    </section>
  );
}
