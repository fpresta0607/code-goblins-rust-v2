import type { TrainHoldView } from "./train-types";

export function TrainHold({ hold }: { hold: TrainHoldView }) {
  return (
    <p data-feature="merge-train-held" className="flex min-h-control-md items-center text-muted">
      <span className="min-w-0 wrap-anywhere">
        Train held since {hold.since}
        {hold.reason !== null && (
          <>
            : <bdi>{hold.reason}</bdi>
          </>
        )}
      </span>
    </p>
  );
}
