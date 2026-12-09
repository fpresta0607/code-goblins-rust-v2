export function RadarLegend({ modelName }: { modelName: string }) {
  return (
    <ul className="grid gap-1 text-xs text-muted">
      <li className="flex items-center gap-2">
        <i className="w-4 border-t-2 border-dashed border-waiting" />
        what this stage needs
      </li>
      <li className="flex items-center gap-2">
        <i className="w-4 border-t-2 border-working" />
        <span className="min-w-0 wrap-anywhere">{modelName}</span>
      </li>
    </ul>
  );
}
