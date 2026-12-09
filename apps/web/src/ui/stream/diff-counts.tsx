export function DiffCounts({ added, removed }: { added?: number; removed?: number }) {
  return (
    <span className="flex gap-2">
      {added !== undefined && <span className="text-working">{`+${added}`}</span>}
      {removed !== undefined && <span className="text-danger">{`-${removed}`}</span>}
    </span>
  );
}
