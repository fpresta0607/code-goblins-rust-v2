import { phraseAnchor, pointAt, pointWords, STAGES_COMPONENT, type NoteAnchor, type PlanMark, type QuestionOption } from "../plan-notes";
import { MarkedPicture } from "../ui/cards/marked-picture";
import { PlanQuestion } from "../ui/cards/plan-question";
import { PlanStage } from "../ui/cards/plan-stage";
import { PlanText } from "../ui/cards/plan-text";
import { StageGraph } from "../ui/stage-graph";
import { BANNER_TEXT, CHARGE_TEXT, PICTURE_TITLE, PLAN_QUESTION, PLAN_STAGE_ROWS } from "./card-fixtures";
import { PageSample } from "./page-sample";

type PlanDocumentFixtureProps = {
  marks: readonly PlanMark[];
  answerId: string | null;
  onPick?: (anchor: NoteAnchor, target: string) => void;
  onAnswer?: (option: QuestionOption) => void;
  onGoToNote?: (number: number) => void;
};

const TEXTS = [
  { stage: "Retry failed charges", id: "charge:0", text: CHARGE_TEXT },
  { stage: "Show the retry banner", id: "banner:0", text: BANNER_TEXT },
];

export function PlanDocumentFixture({ marks, answerId, onPick, onAnswer, onGoToNote }: PlanDocumentFixtureProps) {
  const pickPhrase = (id: string, text: string, start: number, end: number) => {
    const anchor = phraseAnchor(id, text, start, end);
    if (anchor) onPick?.(anchor, `“${anchor.quote}”`);
  };
  const writing = marks.find((mark) => mark.isWriting)?.anchor;
  return (
    <div className="grid gap-4">
      <StageGraph
        rows={PLAN_STAGE_ROWS}
        direction="down"
        renderStage={(stage) => (
          <PlanStage
            title={stage.title}
            detail={stage.detail}
            marks={marks.filter((mark) => mark.anchor.kind === "part" && mark.anchor.part_id === stage.id)}
            onTakeNote={onPick && (() => onPick({ kind: "part", component_id: STAGES_COMPONENT, part_id: stage.id }, stage.title))}
            onGoToNote={onGoToNote}
          />
        )}
      />
      {TEXTS.map(({ stage, id, text }) => (
        <section key={id} aria-label={stage} className="grid gap-2">
          <h4 className="font-semibold">{stage}</h4>
          <PlanText
            label={`${stage} instruction`}
            text={text}
            marks={marks.flatMap((mark) => (mark.anchor.kind === "phrase" && mark.anchor.component_id === id ? [{ ...mark, start: mark.anchor.start, end: mark.anchor.end }] : []))}
            onPick={onPick && ((start, end) => pickPhrase(id, text, start, end))}
            onGoToNote={onGoToNote}
          />
          {id === "charge:0" && (
            <PlanQuestion
              question={PLAN_QUESTION}
              answerId={answerId}
              mark={marks.find((mark) => mark.anchor.kind === "question") ?? null}
              onAnswer={onAnswer}
              onGoToNote={onGoToNote}
            />
          )}
          {id === "banner:0" && (
            <MarkedPicture
              title={PICTURE_TITLE}
              point={writing?.kind === "point" ? writing : null}
              marks={marks.flatMap((mark) => (mark.anchor.kind === "point" ? [{ ...mark, x: mark.anchor.x, y: mark.anchor.y }] : []))}
              onPlace={
                onPick &&
                ((point) => {
                  const anchor = pointAt("banner:1", point.x, point.y);
                  onPick(anchor, `${PICTURE_TITLE}, ${pointWords(anchor.x, anchor.y)}`);
                })
              }
              onGoToNote={onGoToNote}
            >
              <PageSample />
            </MarkedPicture>
          )}
        </section>
      ))}
    </div>
  );
}
