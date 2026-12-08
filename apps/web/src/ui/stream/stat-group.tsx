export type Stat = { value: string; label: string; tone?: "working" | "waiting" | "danger" };

const TONE_CLASSES = { working: "text-working", waiting: "text-waiting", danger: "text-danger" } as const;

export function StatGroup({ stats }: { stats: readonly Stat[] }) {
  return (
    <ul className="flex flex-wrap gap-x-8 gap-y-2">
      {stats.map((stat) => (
        <li key={stat.label} className="grid">
          <span className={`font-display text-xl leading-tight ${stat.tone ? TONE_CLASSES[stat.tone] : ""}`}>{stat.value}</span>
          <span className="text-xs text-muted">{stat.label}</span>
        </li>
      ))}
    </ul>
  );
}
