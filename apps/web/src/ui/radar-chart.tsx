import { RADAR_HEIGHT, RADAR_WIDTH, RADAR_DOT_SIZE, radarGeometry } from "./radar-geometry";

type RadarChartProps = {
  label: string;
  axes: readonly string[];
  need: readonly number[];
  fit: readonly (number | null)[];
};

export function RadarChart({ label, axes, need, fit }: RadarChartProps) {
  const geometry = radarGeometry(axes, need, fit);
  return (
    <svg viewBox={`0 0 ${RADAR_WIDTH} ${RADAR_HEIGHT}`} role="img" aria-label={label} className="h-auto w-full">
      {geometry.rings.map((points) => (
        <polygon key={points} points={points} className="fill-none stroke-divider" strokeWidth={1} />
      ))}
      {geometry.spokes.map((spoke) => (
        <line key={`${spoke.x}-${spoke.y}`} x1={160} y1={128} x2={spoke.x} y2={spoke.y} className="stroke-divider" strokeWidth={1} />
      ))}
      <polygon points={geometry.need} className="fill-none stroke-waiting" strokeWidth={1.5} strokeDasharray="5 4" />
      {geometry.fit === null ? (
        geometry.fitRuns.map((points) => <polyline key={points} points={points} className="fill-none stroke-working" strokeWidth={2} />)
      ) : (
        <polygon points={geometry.fit} className="fill-working/20 stroke-working" strokeWidth={2} />
      )}
      {geometry.dots.map((dot) => (
        <rect
          key={`${dot.x}-${dot.y}`}
          x={dot.x - RADAR_DOT_SIZE / 2}
          y={dot.y - RADAR_DOT_SIZE / 2}
          width={RADAR_DOT_SIZE}
          height={RADAR_DOT_SIZE}
          className="fill-working"
        />
      ))}
      {geometry.labels.map((axis) => (
        <text key={axis.text} x={axis.x} y={axis.y + 4} textAnchor="middle" className="fill-muted font-mono text-xs">
          {axis.text}
        </text>
      ))}
    </svg>
  );
}
