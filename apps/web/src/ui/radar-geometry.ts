export const RADAR_WIDTH = 320;
export const RADAR_HEIGHT = 256;
export const RADAR_CENTER = { x: 160, y: 128 } as const;
export const RADAR_RADIUS = 82;
export const RADAR_LABEL_RADIUS = 104;
export const RADAR_DOT_SIZE = 6;
const RING_FRACTIONS = [1 / 3, 2 / 3, 1] as const;

export type Point = { x: number; y: number };

export function radarPoint(axisIndex: number, axisCount: number, fraction: number): Point {
  const angle = -Math.PI / 2 + (axisIndex * 2 * Math.PI) / axisCount;
  return {
    x: RADAR_CENTER.x + Math.cos(angle) * RADAR_RADIUS * fraction,
    y: RADAR_CENTER.y + Math.sin(angle) * RADAR_RADIUS * fraction,
  };
}

export function toPolygonPoints(points: readonly Point[]): string {
  return points.map((point) => `${point.x.toFixed(1)},${point.y.toFixed(1)}`).join(" ");
}

function clamp(value: number): number {
  return Math.min(1, Math.max(0, value));
}

export function radarGeometry(axes: readonly string[], need: readonly number[], fit: readonly number[]) {
  const count = axes.length;
  const polygon = (values: readonly number[]) => values.map((value, index) => radarPoint(index, count, clamp(value)));
  return {
    rings: RING_FRACTIONS.map((fraction) => toPolygonPoints(axes.map((_, index) => radarPoint(index, count, fraction)))),
    spokes: axes.map((_, index) => radarPoint(index, count, 1)),
    need: toPolygonPoints(polygon(need)),
    fit: toPolygonPoints(polygon(fit)),
    dots: polygon(fit),
    labels: axes.map((axis, index) => {
      const point = radarPoint(index, count, RADAR_LABEL_RADIUS / RADAR_RADIUS);
      return { text: axis, x: point.x, y: point.y };
    }),
  };
}
