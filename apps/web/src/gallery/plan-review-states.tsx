import { NOTES_BOUNDARY_LINES } from "../plan-notes";
import { PLAN_NOTES } from "./card-fixtures";
import { PlanReviewState } from "./plan-review-state";
import { StateGrid } from "./state-grid";

const [PHRASE_NOTE, STAGE_NOTE, POINT_NOTE, ANSWER] = PLAN_NOTES;

export function PlanReviewStates() {
  return (
    <StateGrid title="Plan review: notes of each kind, changed, not served and answered">
      <PlanReviewState detail="a phrase noted" notes={PLAN_NOTES} marked={PHRASE_NOTE.anchor} />
      <PlanReviewState detail="a stage noted" notes={PLAN_NOTES} marked={STAGE_NOTE.anchor} />
      <PlanReviewState detail="a point noted" notes={PLAN_NOTES} marked={POINT_NOTE.anchor} />
      <PlanReviewState detail="question answered" notes={[ANSWER]} marked={ANSWER.anchor} />
      <PlanReviewState detail="marking a stage" marked={{ kind: "part", component_id: "stages", part_id: "charge" }} target="Retry failed charges" />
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
