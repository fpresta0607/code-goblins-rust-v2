import { phraseAnchor, pointAt, pointWords, STAGES_COMPONENT, type NoteAnchor, type QuestionOption } from "../plan-notes";
import { MarkedPicture } from "../ui/cards/marked-picture";
import { PlanQuestion } from "../ui/cards/plan-question";
import { PlanStage } from "../ui/cards/plan-stage";
import { PlanText } from "../ui/cards/plan-text";
import { StageGraph } from "../ui/stage-graph";
import { BANNER_TEXT, CHARGE_TEXT, PICTURE_TITLE, PLAN_QUESTION, PLAN_STAGE_ROWS } from "./card-fixtures";
import { PageSample } from "./page-sample";

type PlanDocumentFixtureProps = {
  marked: NoteAnchor | null;
  answerId: string | null;
  onPick?: (anchor: NoteAnchor, target: string) => void;
  onAnswer?: (option: QuestionOption) => void;
};

const TEXTS = [
  { stage: "Retry failed charges", id: "charge:0", text: CHARGE_TEXT },
  { stage: "Show the retry banner", id: "banner:0", text: BANNER_TEXT },
];

export function PlanDocumentFixture({ marked, answerId, onPick, onAnswer }: PlanDocumentFixtureProps) {
  const pickPhrase = (id: string, text: string, start: number, end: number) => {
    const anchor = phraseAnchor(id, text, start, end);
    if (anchor) onPick?.(anchor, `“${anchor.quote}”`);
  };
  return (
    <div className="grid gap-4">
      <StageGraph
        rows={PLAN_STAGE_ROWS}
        direction="down"
        renderStage={(stage) => (
          <PlanStage
            title={stage.title}
            detail={stage.detail}
            isMarked={marked?.kind === "part" && marked.part_id === stage.id}
            onTakeNote={onPick && (() => onPick({ kind: "part", component_id: STAGES_COMPONENT, part_id: stage.id }, stage.title))}
          />
        )}
      />
      {TEXTS.map(({ stage, id, text }) => (
        <section key={id} aria-label={stage} className="grid gap-2">
          <h4 className="font-semibold">{stage}</h4>
          <PlanText
            label={`${stage} instruction`}
            text={text}
            mark={marked?.kind === "phrase" && marked.component_id === id ? marked : null}
            onPick={onPick && ((start, end) => pickPhrase(id, text, start, end))}
          />
          {id === "charge:0" && <PlanQuestion question={PLAN_QUESTION} answerId={answerId} isMarked={marked?.kind === "question"} onAnswer={onAnswer} />}
          {id === "banner:0" && (
            <MarkedPicture
              title={PICTURE_TITLE}
              point={marked?.kind === "point" ? marked : null}
              onPlace={
                onPick &&
                ((point) => {
                  const anchor = pointAt("banner:1", point.x, point.y);
                  onPick(anchor, `${PICTURE_TITLE}, ${pointWords(anchor.x, anchor.y)}`);
                })
              }
            >
              <PageSample />
            </MarkedPicture>
          )}
        </section>
      ))}
    </div>
  );
}
