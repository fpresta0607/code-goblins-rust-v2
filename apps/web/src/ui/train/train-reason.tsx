import { Icon } from "../../Icon";
import type { TrainReasonView } from "./train-types";

export function TrainReason({ reason }: { reason: TrainReasonView }) {
  if (reason.isPossibleMerge) {
    return (
      <p data-feature="merge-train-possible-merge" className="flex items-start gap-2 font-semibold text-waiting">
        <Icon name="alert" className="mt-1 flex-none" />
        <span className="min-w-0 wrap-anywhere">
          <bdi>{reason.text}</bdi>
        </span>
      </p>
    );
  }
  return (
    <p className="wrap-anywhere">
      <bdi>{reason.text}</bdi>
    </p>
  );
}
