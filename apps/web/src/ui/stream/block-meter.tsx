import { joinClasses } from "../join-classes";

export function BlockMeter({ lit, label }: { lit: readonly boolean[]; label: string }) {
  return (
    <span role="img" aria-label={label} className="flex flex-wrap gap-1">
      {lit.map((isLit, index) => (
        <i key={index} className={joinClasses("h-2 w-3", isLit ? "bg-action" : "bg-tint")} />
      ))}
    </span>
  );
}
