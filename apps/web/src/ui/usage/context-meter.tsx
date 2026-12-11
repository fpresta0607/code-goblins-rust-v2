import type { GoblinContext } from "../../settings-api";
import { CardFoot } from "../cards/card-foot";
import { contextFigures, contextNotes, contextSegments, isNearCompaction } from "../context-meter";
import { formatTokens } from "../figure-format";
import { BarList } from "../stream/bar-list";
import { StatGroup, type Stat } from "../stream/stat-group";
import { StateLine } from "../state-line";
import { TextButton } from "../text-button";

type ContextMeterProps = {
  context: GoblinContext;
  /** Absent where compacting on demand is not offered. */
  onCompact?: () => void;
};

/** How full a goblin's context is, what fills it and when it will compact. */
export function ContextMeter({ context, onCompact }: ContextMeterProps) {
  const figures = contextFigures(context);
  const segments = contextSegments(context);
  const stats: Stat[] = [{ value: figures.share, label: figures.fill, tone: isNearCompaction(context) ? "waiting" : undefined }];
  if (figures.compactsAt) stats.push({ value: figures.compactsAt, label: "compacts at" });
  return (
    <div className="grid gap-4">
      <StatGroup stats={stats} />
      <BarList
        isWide
        label={`What fills the context of ${context.quest}: ${segments.map((segment) => `${segment.label} ${formatTokens(segment.tokens)}`).join(", ")}`}
        bars={segments.map((segment) => ({ label: segment.label, value: formatTokens(segment.tokens), ratio: segment.ratio, isMuted: segment.isFree }))}
      />
      {contextNotes(context).map((note) => (
        <StateLine key={note} kind="note" text={note} />
      ))}
      {onCompact && (
        <CardFoot>
          <span className="flex-1" />
          <TextButton onClick={onCompact}>Compact now</TextButton>
        </CardFoot>
      )}
    </div>
  );
}
