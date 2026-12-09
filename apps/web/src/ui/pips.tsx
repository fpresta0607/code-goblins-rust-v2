/** The moving mark for work the runtime reports as in progress. */
export function Pips({ label }: { label: string }) {
  return (
    <span role="img" aria-label={label} className="flex gap-1">
      <i className="pip" />
      <i className="pip" />
      <i className="pip" />
    </span>
  );
}
