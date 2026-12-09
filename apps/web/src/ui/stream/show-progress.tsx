import { Icon } from "../../Icon";
import { BlockMeter } from "./block-meter";

type ShowProgressProps = {
  stepsDone: number | null;
  stepsTotal: number | null;
  stage: string | null;
  happened: string;
  next: string | null;
};

export function ShowProgress({ stepsDone, stepsTotal, stage, happened, next }: ShowProgressProps) {
  return (
    <div className="grid grid-cols-1 gap-1 text-sm">
      <span className="flex flex-wrap items-center gap-3">
        {stepsDone !== null && stepsTotal !== null && (
          <>
            <BlockMeter lit={Array.from({ length: stepsTotal }, (_, index) => index < stepsDone)} label={`${stepsDone} of ${stepsTotal} steps done`} />
            <span className="text-xs text-muted">{`${stepsDone} of ${stepsTotal}`}</span>
          </>
        )}
        {stage && <span className="font-semibold">{stage}</span>}
      </span>
      <span className="flex items-start gap-2">
        <Icon name="check" className="mt-1 flex-none text-working" />
        {happened}
      </span>
      {next && (
        <span className="flex items-start gap-2 text-muted">
          <Icon name="next" className="mt-1 flex-none" />
          {next}
        </span>
      )}
    </div>
  );
}
