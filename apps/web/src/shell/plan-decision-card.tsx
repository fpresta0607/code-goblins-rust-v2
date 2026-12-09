import { useEffect, useMemo, useRef, useState } from "react";
import { projectOfChat } from "../chat-session";
import type { Decision } from "../decision-queue";
import { FIELD_PANE } from "../dictation";
import { CHANGED_AND_READ_AGAIN, isSameGraph, PLAYBOOK_NAME_MAX_BYTES, type PlanGraph } from "../plan-graph";
import {
  isAnsweredOnly,
  isTooLong,
  NOTES_BOUNDARY_LINES,
  notesBoundary,
  phraseAnchor,
  planComponents,
  planMarks,
  planQuestions,
  pointAt,
  pointWords,
  QUOTE_MAX_BYTES,
  STAGES_COMPONENT,
  type NoteAnchor,
  type PlanMark,
  type PlanNote,
  type PlanQuestion as Question,
  type PlanReviewDraft,
  type Point,
  withAnswer,
} from "../plan-notes";
import { CardPager } from "../ui/cards/card-pager";
import type { PlanAnswer } from "../ui/cards/plan-answer-line";
import { PlanEditor } from "../ui/cards/plan-editor";
import { PlanQuestion } from "../ui/cards/plan-question";
import { PlanReview } from "../ui/cards/plan-review";
import { PlanStage } from "../ui/cards/plan-stage";
import { PlanText } from "../ui/cards/plan-text";
import { StageGraph } from "../ui/stage-graph";
import { stageLayers } from "../ui/stage-layers";
import { TextButton } from "../ui/text-button";
import { TextField } from "../ui/text-field";
import { errorMessage } from "../use-polled";
import { DECLINE_NOTE_MAX_BYTES, type PortfolioProposal } from "../workspace-api";
import { Artifact } from "./artifact";
import { summarizeDecision } from "./decision-copy";
import { DictationLine } from "./dictation-line";
import type { DecisionPager } from "./decision-pager";
import { PlanPicture } from "./plan-picture";
import { useShell } from "./shell-context";
import { StatusLine } from "./status-line";
import { useComposerDictation } from "./use-composer-dictation";

type PlanDecisionCardProps = {
  decision: Extract<Decision, { kind: "plan" }>;
  pager: DecisionPager;
  failure: string;
};

const anchorKey = (anchor: NoteAnchor) => {
  if (anchor.kind === "part") return `${anchor.component_id}/${anchor.part_id}`;
  return anchor.kind === "question" ? `question:${anchor.question_id}` : anchor.component_id;
};

export function PlanDecisionCard({ decision, pager, failure }: PlanDecisionCardProps) {
  const { api, decisions, crewSources, ceoChat, projects, dictation } = useShell();
  const { proposal: summaryRow } = decision;
  const [plan, setPlan] = useState<{ proposal: PortfolioProposal; graph: PlanGraph | null; questions: readonly Question[] } | null>(null);
  const [readCount, setReadCount] = useState(0);
  const [wasReadAgain, setWasReadAgain] = useState(false);
  const { editDrafts } = decisions;
  const [editing, setEditing] = useState<PlanGraph | null>(() => editDrafts.get(decision.id)?.graph ?? null);
  const [playbookName, setPlaybookName] = useState<string | null>(() => editDrafts.get(decision.id)?.playbookName ?? null);
  const [savedAs, setSavedAs] = useState("");
  const [namingReturn, setNamingReturn] = useState(0);
  const savePlaybookRef = useRef<HTMLButtonElement>(null);
  const [loadError, setLoadError] = useState("");
  const { reviewDrafts } = decisions;
  const [draftKey] = useState(() => `${decision.id}:${summaryRow.revision}`);
  const [review, setReview] = useState<PlanReviewDraft>(() => reviewDrafts.get(draftKey) ?? { revision: summaryRow.revision, notes: [], pending: null, draft: "", refusal: null });
  const { revision: shownRevision, notes, pending, draft, refusal } = review;
  const [focusedId, setFocusedId] = useState<number | null>(null);
  const [isPhraseTooLong, setIsPhraseTooLong] = useState(false);
  const [declineNote, setDeclineNote] = useState<string | null>(null);
  const [fieldRequest, setFieldRequest] = useState(0);
  const [returnRequest, setReturnRequest] = useState(0);
  const fieldRef = useRef<HTMLInputElement>(null);
  const documentRef = useRef<HTMLDivElement>(null);
  const listRef = useRef<HTMLOListElement>(null);
  const markOriginRef = useRef<HTMLElement | null>(null);
  const isGoingToNote = useRef(false);
  const voice = useComposerDictation(dictation, {
    key: `plan-notes:${decision.id}`,
    pane: FIELD_PANE,
    projectId: projectOfChat(ceoChat, projects),
    field: fieldRef,
    draft: review.draft,
    setDraft: (next) => setReview((current) => ({ ...current, draft: next })),
  });

  useEffect(() => {
    let isCurrent = true;
    api
      .shownProposal(summaryRow.id)
      .then(({ proposal: loaded, graph }) => ({ proposal: loaded, graph, questions: planQuestions(loaded.spec.questions, loaded.spec.nodes.map((node) => node.id)) }))
      .then(
        (loaded) => {
          if (!isCurrent) return;
          const { revision } = loaded.proposal;
          setPlan(loaded);
          if (revision !== undefined) setReview((current) => (current.notes.length > 0 || current.revision === revision ? current : { ...current, revision }));
        },
        (error: unknown) => {
          if (isCurrent) setLoadError(errorMessage(error));
        },
      );
    return () => {
      isCurrent = false;
    };
  }, [api, summaryRow.id, readCount]);

  useEffect(() => {
    if (fieldRequest > 0) fieldRef.current?.focus();
  }, [fieldRequest]);

  useEffect(() => {
    if (namingReturn > 0) savePlaybookRef.current?.focus();
  }, [namingReturn]);

  useEffect(() => {
    if (returnRequest > 0) markOriginRef.current?.focus();
  }, [returnRequest]);

  useEffect(() => {
    reviewDrafts.set(draftKey, review);
  }, [reviewDrafts, draftKey, review]);

  useEffect(() => {
    editDrafts.set(decision.id, { graph: editing, playbookName });
  }, [editDrafts, decision.id, editing, playbookName]);

  const proposal = plan?.proposal ?? null;
  const questions = plan?.questions ?? [];
  const stages = useMemo(
    () =>
      plan?.proposal.spec.nodes.map((node) => ({
        id: node.id,
        dependsOn: node.depends_on ?? [],
        title: node.task.title,
        projectId: node.task.project_id,
        components: planComponents(node.id, node.task.instruction),
      })) ?? [],
    [plan],
  );
  const projectName = (projectId: string) => crewSources.projects.find((project) => project.id === projectId)?.name ?? projectId;
  const summary = summarizeDecision(decision, crewSources);
  const proposer = summary.persona === "ceo" ? "CEO" : "goblin";
  const answer: PlanAnswer | undefined =
    summaryRow.state === "pending" ? undefined : summaryRow.state === "revising" ? { state: "revising", proposer } : { state: summaryRow.state, note: summaryRow.note };
  const reportedRevision = shownRevision !== undefined && summaryRow.revision !== undefined && summaryRow.revision < shownRevision ? shownRevision : summaryRow.revision;
  const boundary = notesBoundary(shownRevision, reportedRevision, refusal);
  const canPick = !answer && boundary === null && proposal !== null;
  const graph = plan?.graph ?? null;
  const canSavePlaybook = canPick && graph !== null;
  const canEdit = canSavePlaybook && notes.length === 0 && !proposal.spec.nodes.some((node) => node.follows !== undefined);
  const status = wasReadAgain ? CHANGED_AND_READ_AGAIN : savedAs ? `Saved as ${savedAs}` : "";
  const marks = planMarks(notes, canPick ? (pending?.anchor ?? null) : null, focusedId);
  const marksWhere = (isHere: (anchor: NoteAnchor) => boolean): PlanMark[] => marks.filter((mark) => isHere(mark.anchor));
  const isDeclineTooLong = declineNote !== null && isTooLong(declineNote.trim(), DECLINE_NOTE_MAX_BYTES);
  const notice = failure || (isDeclineTooLong ? "That note is too long to send with a decline" : "") || (isPhraseTooLong ? "That phrase is too long" : "");

  const changeNotes = (update: (current: readonly PlanNote[]) => readonly PlanNote[]) => setReview((current) => ({ ...current, notes: update(current.notes) }));
  const takeNote = () => {
    markOriginRef.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    setFieldRequest((count) => count + 1);
  };
  const goToNote = (number: number) => {
    isGoingToNote.current = true;
    listRef.current?.children.item(number - 1)?.querySelector("button")?.focus();
    isGoingToNote.current = false;
  };
  const pick = (anchor: NoteAnchor, target: string) => {
    setIsPhraseTooLong(false);
    setReview((current) => ({ ...current, pending: { anchor, target } }));
  };
  const pickPhrase = (componentId: string, text: string, start: number, end: number) => {
    const anchor = phraseAnchor(componentId, text, start, end);
    if (!anchor) return;
    if (isTooLong(anchor.quote, QUOTE_MAX_BYTES)) setIsPhraseTooLong(true);
    else pick(anchor, `“${anchor.quote}”`);
  };
  const pickPoint = (componentId: string, title: string, point: Point) => {
    const anchor = pointAt(componentId, point.x, point.y);
    pick(anchor, `${title}, ${pointWords(anchor.x, anchor.y)}`);
  };
  const answerOf = (questionId: string) => notes.find((note) => note.anchor.kind === "question" && note.anchor.question_id === questionId)?.anchor;
  const show = (id: number) => {
    const note = notes.find((candidate) => candidate.id === id);
    if (note) documentRef.current?.querySelector(`[data-anchor="${CSS.escape(anchorKey(note.anchor))}"]`)?.scrollIntoView({ block: "nearest" });
  };
  const send = async () => {
    if (shownRevision === undefined) return;
    const outcome = await decisions.revisePlan(decision.id, summaryRow, shownRevision, notes);
    if (outcome === "unserved" || outcome === "changed") setReview((current) => ({ ...current, refusal: outcome }));
  };
  const readAgain = () => {
    setEditing(null);
    setPlaybookName(null);
    setSavedAs("");
    if (notes.length > 0) {
      setReview((current) => ({ ...current, refusal: "changed" }));
      return;
    }
    setWasReadAgain(true);
    setReadCount((count) => count + 1);
  };
  const closeNaming = () => {
    setPlaybookName(null);
    decisions.clearFailure();
    setNamingReturn((count) => count + 1);
  };
  const saveEdit = async () => {
    if (!editing || shownRevision === undefined) return;
    const outcome = await decisions.editPlan(decision.id, summaryRow, shownRevision, editing);
    if (outcome === "changed") readAgain();
    if (outcome === null || outcome === "changed") return;
    const { proposal: edited } = outcome;
    setPlan({ ...outcome, questions: planQuestions(edited.spec.questions, edited.spec.nodes.map((node) => node.id)) });
    setReview((current) => ({ ...current, revision: edited.revision ?? current.revision }));
    setEditing(null);
    setWasReadAgain(false);
  };
  const savePlaybook = async () => {
    if (playbookName === null || !playbookName.trim() || shownRevision === undefined) return;
    const outcome = await decisions.savePlaybook(decision.id, summaryRow, shownRevision, playbookName);
    if (outcome === "changed") readAgain();
    if (outcome === null || outcome === "changed") return;
    setSavedAs(outcome.title);
    setWasReadAgain(false);
    setPlaybookName(null);
    setNamingReturn((count) => count + 1);
  };
  const answerAtRevision = async (sent: Promise<unknown>) => {
    if ((await sent) === "changed") readAgain();
  };

  if (editing && graph) {
    return (
      <div data-feature="plan-card" className="flex h-full min-h-0 flex-col">
        <div className="min-h-0 flex-1">
          <PlanEditor
            title={summaryRow.title}
            graph={editing}
            storedStageIds={graph.stages.map((stage) => stage.id)}
            projects={crewSources.projects}
            isBusy={decisions.busyId !== null}
            isChanged={!isSameGraph(editing, graph)}
            failure={failure}
            onChange={setEditing}
            onCancel={() => {
              setEditing(null);
              decisions.clearFailure();
            }}
            onSave={() => void saveEdit()}
          />
        </div>
      </div>
    );
  }

  return (
    <div data-feature="plan-card" className="flex h-full min-h-0 flex-col">
      {pager.total > 1 && (
        <div className="flex flex-none items-center gap-1 px-6 pt-2">
          <CardPager index={pager.position} total={pager.total} onChange={pager.onPositionChange} />
        </div>
      )}
      {notice && <StatusLine tone="danger" text={notice} className="flex-none px-6 pt-2" />}
      {status && <StatusLine text={status} className="flex-none px-6 pt-2" />}
      <div className="min-h-0 flex-1">
        <PlanReview
          persona={summary.persona}
          asker={summary.persona === "ceo" ? "The CEO proposes this plan" : "A goblin proposes this plan"}
          title={summaryRow.title}
          proposer={proposer}
          document={
            <div ref={documentRef} className="grid gap-4">
              {!proposal && <StatusLine text={loadError || "Opening the plan"} tone={loadError ? "danger" : "muted"} />}
              {canSavePlaybook && playbookName === null && (
                <div className="flex flex-wrap items-center gap-1">
                  {canEdit && (
                    <TextButton
                      onClick={() => {
                        setReview((current) => ({ ...current, pending: null, draft: "" }));
                        setEditing(graph);
                      }}
                    >
                      Edit
                    </TextButton>
                  )}
                  <TextButton ref={savePlaybookRef} onClick={() => setPlaybookName("")}>
                    Save playbook
                  </TextButton>
                </div>
              )}
              {canSavePlaybook && playbookName !== null && (
                <div data-feature="plan-save" className="flex flex-wrap items-center gap-1">
                  <div className="min-w-0 flex-1">
                    <TextField
                      icon="list"
                      label="Playbook name"
                      maxLength={PLAYBOOK_NAME_MAX_BYTES}
                      autoFocus
                      value={playbookName}
                      onChange={setPlaybookName}
                      onEnter={() => void savePlaybook()}
                      onEscape={closeNaming}
                    />
                  </div>
                  <TextButton onClick={closeNaming}>Cancel</TextButton>
                  <TextButton disabled={decisions.busyId !== null || !playbookName.trim()} onClick={() => void savePlaybook()}>
                    Save
                  </TextButton>
                </div>
              )}
              {proposal && (
                <StageGraph
                  rows={stageLayers(stages)}
                  direction="down"
                  renderStage={(stage) => (
                    <div data-anchor={`${STAGES_COMPONENT}/${stage.id}`}>
                      <PlanStage
                        title={stage.title}
                        detail={projectName(stage.projectId)}
                        marks={marksWhere((anchor) => anchor.kind === "part" && anchor.part_id === stage.id)}
                        onGoToNote={goToNote}
                        onTakeNote={
                          canPick
                            ? () => {
                                pick({ kind: "part", component_id: STAGES_COMPONENT, part_id: stage.id }, stage.title);
                                takeNote();
                              }
                            : undefined
                        }
                      />
                    </div>
                  )}
                />
              )}
              {stages.map((stage) => (
                <section key={stage.id} aria-label={stage.title} className="grid gap-2">
                  <h4 className="font-semibold">{stage.title}</h4>
                  {stage.components.map((component) => (
                    <div key={component.id} data-anchor={component.id}>
                      {component.kind === "text" && (
                        <PlanText
                          label={`${stage.title} instruction`}
                          text={component.text}
                          marks={marks.flatMap((mark) =>
                            mark.anchor.kind === "phrase" && mark.anchor.component_id === component.id ? [{ ...mark, start: mark.anchor.start, end: mark.anchor.end }] : [],
                          )}
                          onGoToNote={goToNote}
                          onPick={canPick ? (start, end) => pickPhrase(component.id, component.text, start, end) : undefined}
                          onTakeNote={canPick ? takeNote : undefined}
                        />
                      )}
                      {component.kind === "picture" && (
                        <PlanPicture
                          projectId={stage.projectId}
                          picture={component.picture}
                          point={canPick && pending?.anchor.kind === "point" && pending.anchor.component_id === component.id ? pending.anchor : null}
                          marks={marks.flatMap((mark) =>
                            mark.anchor.kind === "point" && mark.anchor.component_id === component.id ? [{ ...mark, x: mark.anchor.x, y: mark.anchor.y }] : [],
                          )}
                          onGoToNote={goToNote}
                          onPlace={canPick ? (point) => pickPoint(component.id, component.picture.title, point) : undefined}
                          onTakeNote={canPick ? takeNote : undefined}
                        />
                      )}
                      {component.kind === "artifact" && <Artifact part={component.part} projectId={stage.projectId} />}
                    </div>
                  ))}
                  {questions
                    .filter((question) => question.node_id === stage.id)
                    .map((question) => {
                      const chosen = answerOf(question.id);
                      return (
                        <div key={question.id} data-anchor={`question:${question.id}`}>
                          <PlanQuestion
                            question={question}
                            answerId={chosen?.kind === "question" ? chosen.option_id : null}
                            mark={marksWhere((anchor) => anchor.kind === "question" && anchor.question_id === question.id).at(0) ?? null}
                            onGoToNote={goToNote}
                            onAnswer={canPick ? (option) => changeNotes((current) => withAnswer(current, question, option)) : undefined}
                          />
                        </div>
                      );
                    })}
                </section>
              ))}
            </div>
          }
          notes={{
            isServed: boundary !== "unserved",
            items: notes,
            target: pending?.target ?? null,
            draft,
            hasPictures: stages.some((stage) => stage.components.some((component) => component.kind === "picture")),
            isAnsweredOnly: isAnsweredOnly(questions, notes),
            fieldRef,
            listRef,
            onDictate: voice.onDictate ?? null,
            onDraftChange: (next) => setReview((current) => ({ ...current, draft: next })),
            onAdd: () => {
              setReview((current) =>
                current.pending
                  ? {
                      ...current,
                      notes: [...current.notes, { id: (current.notes.at(-1)?.id ?? 0) + 1, anchor: current.pending.anchor, target: current.pending.target, text: current.draft.trim() }],
                      pending: null,
                      draft: "",
                    }
                  : current,
              );
              setReturnRequest((count) => count + 1);
            },
            dictationPhase: voice.phase,
            dictationLine: <DictationLine voice={voice} />,
            onFocus: (id) => {
              setFocusedId(id);
              if (id !== null && !isGoingToNote.current) show(id);
            },
            onShow: show,
            onEdit: (id, text) => changeNotes((current) => current.map((note) => (note.id === id ? { ...note, text } : note))),
            onRemove: (id) => {
              changeNotes((current) => current.filter((note) => note.id !== id));
              setFocusedId(null);
            },
            onSend: () => void send(),
          }}
          boundary={boundary ? NOTES_BOUNDARY_LINES[boundary] : undefined}
          isBusy={decisions.busyId !== null || !proposal}
          answer={answer}
          decline={{
            note: declineNote,
            onNoteChange: setDeclineNote,
            onConfirm: () => {
              if (declineNote !== null && !isDeclineTooLong) void answerAtRevision(decisions.declinePlan(decision.id, summaryRow, declineNote, shownRevision));
            },
          }}
          onApprove={() => void answerAtRevision(decisions.approvePlan(decision.id, summaryRow, shownRevision))}
        />
      </div>
    </div>
  );
}
