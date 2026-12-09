export function WaitingReason({ reason, isHeld = false }: { reason: string; isHeld?: boolean }) {
  if (isHeld) {
    return (
      <span data-feature="quest-held" className="whitespace-normal wrap-anywhere">
        {reason}
      </span>
    );
  }
  return <span className="whitespace-normal wrap-anywhere">{reason}</span>;
}
