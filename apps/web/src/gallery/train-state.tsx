import { MergeTrainList } from "../ui/train/merge-train-list";
import type { RemovalState, TrainGroupView } from "../ui/train/train-types";
import { noop } from "./fixtures";
import { StateTile } from "./state-tile";

type TrainStateProps = { detail: string; groups: readonly TrainGroupView[]; removal: RemovalState };

export function TrainState({ detail, groups, removal }: TrainStateProps) {
  return (
    <StateTile icon="inbox" name="Command Center" detail={detail}>
      <MergeTrainList
        groups={groups}
        removal={removal}
        holdControl={{ busyProjectId: null, failure: null, setHold: async () => false }}
        onOpenQuest={noop}
        onRemove={noop}
        onRetry={noop}
      />
    </StateTile>
  );
}
