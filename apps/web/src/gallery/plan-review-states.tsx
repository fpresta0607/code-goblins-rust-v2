import { NOTES_BOUNDARY_LINES } from "../plan-notes";
import { PLAN_NOTES } from "./card-fixtures";
import { PlanReviewState } from "./plan-review-state";
import { StateGrid } from "./state-grid";

const [PHRASE_NOTE, , POINT_NOTE, ANSWER] = PLAN_NOTES;

export function PlanReviewStates() {
  return (
    <StateGrid title="Plan review: nothing noted, numbered notes, changed, not served and answered">
      <PlanReviewState detail="nothing noted" />
      <PlanReviewState detail="three notes and an answer" notes={PLAN_NOTES} />
      <PlanReviewState detail="a phrase note in focus" notes={PLAN_NOTES} focusedId={PHRASE_NOTE.id} />
      <PlanReviewState detail="a point note in focus" notes={PLAN_NOTES} focusedId={POINT_NOTE.id} />
      <PlanReviewState detail="question answered" notes={[ANSWER]} />
      <PlanReviewState detail="marking a stage" writing={{ anchor: { kind: "part", component_id: "stages", part_id: "charge" }, target: "Retry failed charges" }} />
      <PlanReviewState detail="plan changed" notes={PLAN_NOTES} boundary={NOTES_BOUNDARY_LINES.changed} />
      <PlanReviewState detail="notes not served" isServed={false} boundary={NOTES_BOUNDARY_LINES.unserved} />
      <PlanReviewState detail="notes refused" isServed={false} notes={PLAN_NOTES} boundary={NOTES_BOUNDARY_LINES.unserved} />
      <PlanReviewState detail="notes sent" notes={PLAN_NOTES} answer={{ state: "revising", proposer: "CEO" }} />
      <PlanReviewState detail="declining" isDeclining />
      <PlanReviewState detail="approved" answer={{ state: "approved" }} />
      <PlanReviewState detail="declined" answer={{ state: "declined", note: "Two retries are enough. The bank blocks the third." }} />
    </StateGrid>
  );
}
