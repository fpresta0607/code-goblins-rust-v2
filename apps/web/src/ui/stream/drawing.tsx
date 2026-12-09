export type DrawingTone = "accent" | "muted" | "warning";
export type DrawingStroke = { points: readonly { x: number; y: number }[]; tone: DrawingTone };

const TONE_CLASSES: Readonly<Record<DrawingTone, string>> = {
  accent: "stroke-action",
  muted: "stroke-muted",
  warning: "stroke-waiting",
};

const MARGIN = 4;

export function Drawing({ label, strokes }: { label: string; strokes: readonly DrawingStroke[] }) {
  return (
    <svg
      data-feature="drawing"
      viewBox={`${-MARGIN} ${-MARGIN} ${100 + 2 * MARGIN} ${100 + 2 * MARGIN}`}
      role="img"
      aria-label={label}
      className="block aspect-square w-(--show-height) max-w-full rounded-surface bg-tint"
    >
      {strokes.map((stroke, index) => (
        <polyline
          key={index}
          points={stroke.points.map((point) => `${point.x},${point.y}`).join(" ")}
          className={`fill-none ${TONE_CLASSES[stroke.tone]}`}
          strokeWidth={2}
          strokeLinecap="round"
          strokeLinejoin="round"
          vectorEffect="non-scaling-stroke"
        />
      ))}
    </svg>
  );
}
