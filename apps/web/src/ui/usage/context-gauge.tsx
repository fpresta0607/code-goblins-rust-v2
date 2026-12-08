import type { GoblinContext } from "../../settings-api";
import { contextFigures, contextRatio, gaugeBlocks, isNearCompaction } from "../context-meter";
import { joinClasses } from "../join-classes";

const BLOCK_COUNT = 5;
const BLOCKS = Array.from({ length: BLOCK_COUNT }, (_, index) => index);

type ContextGaugeProps = {
  context: GoblinContext;
  /** Makes the gauge a button, for a goblin tile's title line. */
  onOpen?: () => void;
  isOpen?: boolean;
};

/** How full a goblin's context is, as a block meter and a share. It turns gold at the share where the agent compacts. */
export function ContextGauge({ context, onOpen, isOpen }: ContextGaugeProps) {
  const lit = gaugeBlocks(contextRatio(context), BLOCK_COUNT);
  const litClass = isNearCompaction(context) ? "bg-waiting" : "bg-action";
  const { share } = contextFigures(context);
  const meter = (
    <>
      <span aria-hidden="true" className="flex gap-1">
        {BLOCKS.map((block) => (
          <i key={block} className={joinClasses("h-2 w-3", block < lit ? litClass : "bg-tint")} />
        ))}
      </span>
      <span aria-hidden="true" className="w-8 text-right text-xs text-muted">
        {share}
      </span>
    </>
  );
  const label = `Context ${share} full`;
  if (!onOpen) {
    return (
      <span role="img" aria-label={label} className="flex flex-none items-center gap-2">
        {meter}
      </span>
    );
  }
  return (
    <button
      type="button"
      aria-label={label}
      aria-expanded={isOpen}
      title="Context"
      onClick={onOpen}
      className="flex h-control-md flex-none items-center gap-2 rounded-control px-2 transition-colors hover:bg-tint motion-reduce:transition-none"
    >
      {meter}
    </button>
  );
}
