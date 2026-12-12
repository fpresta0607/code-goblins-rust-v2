import { useMemo, useRef, useState } from "react";
import { attachmentNotice, MAX_ATTACHMENTS, readyIds, roomFor, takable, type AttachmentNotice, type DraftAttachment } from "../chat-attachments";
import { formatAge, questionCopy, questionDecision, questionOptionId, type Decision } from "../decision-queue";
import { FIELD_PANE } from "../dictation";
import { AttachmentList } from "../ui/attachment-list";
import { IconButton } from "../ui/icon-button";
import { OTHER_OPTION_ID } from "../ui/question-answer";
import { QuestionCard } from "../ui/cards/question-card";
import { Artifact } from "./artifact";
import { summarizeDecision } from "./decision-copy";
import { DictationLine } from "./dictation-line";
import { useComposerDictation } from "./use-composer-dictation";
import type { DecisionPager } from "./decision-pager";
import { useShell } from "./shell-context";

type QuestionDecisionCardProps = {
  decision: Extract<Decision, { kind: "question" }>;
  pager: DecisionPager;
};

/** A question for the owner. Dismiss sends the controller's skip answer, so the asker is not left waiting. */
export function QuestionDecisionCard({ decision, pager }: QuestionDecisionCardProps) {
  const { decisions, crewSources, dictation, api } = useShell();
  const { question } = decision;
  const copy = useMemo(() => questionCopy(question.prompt), [question.prompt]);
  const [selectedId, setSelectedId] = useState<string | null>(question.recommended === null ? null : questionOptionId(question.recommended));
  const [otherText, setOtherText] = useState("");
  const field = useRef<HTMLInputElement>(null);
  const picker = useRef<HTMLInputElement>(null);
  const [files, setFiles] = useState<DraftAttachment[]>([]);
  const [notice, setNotice] = useState<AttachmentNotice | null>(null);
  const isWriting = selectedId === OTHER_OPTION_ID;
  const ids = isWriting ? readyIds(files) : [];
  const voice = useComposerDictation(dictation, {
    key: isWriting ? decision.id : undefined,
    pane: FIELD_PANE,
    projectId: question.project_id,
    field,
    draft: otherText,
    setDraft: setOtherText,
  });
  const isListening = voice.phase === "starting" || voice.phase === "listening";
  const remove = (key: string) => setFiles((held) => held.filter((file) => file.key !== key));
  const upload = (offered: File[]) => {
    const chat = question.chat_id;
    if (!chat) return;
    const accepted = takable(offered);
    const room = roomFor(files, accepted.files.length);
    setNotice(room < accepted.files.length ? { tone: "danger", text: "Up to eight files" } : accepted.notice);
    for (const file of accepted.files.slice(0, room)) {
      const key = crypto.randomUUID();
      setFiles((held) => [...held, { key, name: file.name, bytes: file.size, id: null, kind: null }]);
      api.uploadAttachment(chat, key, file, file.name).then(
        (stored) => setFiles((held) => held.some((item) => item.id === stored.id) ? held.filter((item) => item.key !== key) : held.map((item) => item.key === key ? { key, ...stored } : item)),
        (error: unknown) => {
          remove(key);
          setNotice(attachmentNotice(error));
        },
      );
    }
  };
  const summary = summarizeDecision(decision, crewSources);
  return (
    <QuestionCard
      data-feature="question-card"
      persona={summary.persona}
      asker={summary.title}
      age={formatAge(decision.createdAtMs, Date.now())}
      question={copy.question}
      notes={copy.notes}
      evidence={
        copy.evidence.length > 0 && (
          <div className="grid grid-cols-1 gap-3">
            {copy.evidence.map((part, index) => (
              <Artifact key={index} part={part} projectId={question.project_id} />
            ))}
          </div>
        )
      }
      options={question.choices.map((label, index) => ({ id: questionOptionId(index), label, isRecommended: index === question.recommended }))}
      selectedId={selectedId}
      otherText={otherText}
      answerRef={field}
      answerTools={
        <>
          <AttachmentList rows={files} notice={notice} onRemove={remove} />
          <div className="flex items-center gap-1">
            {question.chat_id && question.can_attach !== false && (
              <>
                <input hidden ref={picker} type="file" multiple onChange={(event) => {
                  upload(Array.from(event.target.files ?? []));
                  event.target.value = "";
                }} />
                <IconButton icon="attach" label="Attach" disabled={files.length >= MAX_ATTACHMENTS} onClick={() => picker.current?.click()} />
              </>
            )}
            <IconButton icon={isListening ? "stop-circle" : "mic"} label="Dictate" aria-pressed={isListening} disabled={!voice.onDictate || voice.phase === "transcribing"} onClick={voice.onDictate} />
            <DictationLine voice={voice} />
          </div>
        </>
      }
      position={pager.position}
      total={pager.total}
      isBusy={decisions.busyId !== null || ids === null || voice.phase !== "idle"}
      onSelect={setSelectedId}
      onOtherTextChange={setOtherText}
      onPositionChange={pager.onPositionChange}
      onDismiss={() => void decisions.answerQuestion(decision.id, question, { kind: "skip" })}
      onSend={() => {
        if (selectedId !== null && ids) void decisions.answerQuestion(decision.id, question, questionDecision(selectedId, otherText), ids);
      }}
    />
  );
}
