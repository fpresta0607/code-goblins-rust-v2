import { WorkingGoblin } from "./working-goblin";

export type ReceiptLine = { label: string; value: string; isGood?: boolean };

export function Receipt({ title, lines }: { title: string; lines: readonly ReceiptLine[] }) {
  return (
    <div className="flex items-center gap-4 font-mono text-xs leading-relaxed">
      <WorkingGoblin activity="done" isLarge isStill label={title} />
      <div className="grid min-w-0 flex-1">
        <span className="font-display text-lg leading-snug text-working">{title}</span>
        {lines.map((line) => (
          <span key={line.label} className="flex items-baseline gap-2">
            <span>{line.label}</span>
            <i className="min-w-4 flex-1 border-b-2 border-dotted border-divider" />
            <span className={line.isGood ? "text-working" : undefined}>{line.value}</span>
          </span>
        ))}
      </div>
    </div>
  );
}
