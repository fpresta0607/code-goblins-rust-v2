import { useState } from "react";
import { isSameGraph, type PlanGraph } from "../plan-graph";
import { PlanEditor } from "../ui/cards/plan-editor";
import { noop } from "./fixtures";
import { StateTile } from "./state-tile";

const PROJECTS = [
  { id: "atlas", name: "Atlas" },
  { id: "studio", name: "Studio" },
];

const STORED: PlanGraph = {
  rules: ["Keep the change small."],
  stages: [
    { id: "charge", title: "Retry failed charges", role: "implement", depends_on: [], project_id: "atlas", instruction: "Retry a failed charge twice, then hand the order to support." },
    { id: "banner", title: "Show the retry banner", role: "review", depends_on: ["charge"], project_id: "studio", instruction: "Tell the customer the charge is being retried." },
  ],
};

const WITH_A_NEW_STAGE: PlanGraph = {
  ...STORED,
  stages: [...STORED.stages, { id: "stage-1", title: "", role: "implement", depends_on: ["banner"], project_id: "studio", instruction: "" }],
};

function PlanEditorState({ detail, start, failure }: { detail: string; start: PlanGraph; failure?: string }) {
  const [graph, setGraph] = useState(start);
  return (
    <StateTile isBare icon="inbox" name="Command Center" detail={detail}>
      <PlanEditor
        title="Checkout retry"
        graph={graph}
        storedStageIds={STORED.stages.map((stage) => stage.id)}
        projects={PROJECTS}
        isBusy={false}
        isChanged={!isSameGraph(graph, STORED)}
        failure={failure}
        onChange={setGraph}
        onCancel={() => setGraph(STORED)}
        onSave={noop}
      />
    </StateTile>
  );
}

export function PlanEditorStates() {
  return (
    <>
      <PlanEditorState detail="as proposed" start={STORED} />
      <PlanEditorState detail="a stage added and refused" start={WITH_A_NEW_STAGE} failure="invalid state: stage 3 needs a title and an instruction" />
    </>
  );
}
