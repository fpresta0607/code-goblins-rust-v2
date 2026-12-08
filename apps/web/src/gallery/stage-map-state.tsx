import { useState } from "react";
import { StageMap } from "../ui/stage-map";
import type { StageMapFixture } from "./stage-map-fixtures";
import { StateTile } from "./state-tile";

export function StageMapState({ fixture }: { fixture: StageMapFixture }) {
  const [openStageId, setOpenStageId] = useState(fixture.openStageId);
  return (
    <StateTile icon="task" name="Stage map" detail={fixture.detail}>
      <StageMap label={`Stages, ${fixture.detail}`} rows={fixture.rows} openStageId={openStageId} onSelectStage={setOpenStageId} />
    </StateTile>
  );
}
