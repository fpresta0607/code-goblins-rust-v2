import { isCleanEnd, type RunCard } from "../owner-cards-api.ts";

export type RunStatus = { text: string; tone: "working" | "waiting" | "danger" | "muted" };

export function amountOfTime(seconds: number): string {
  if (seconds % 3600 === 0) return `${seconds / 3600} h`;
  if (seconds % 60 === 0) return `${seconds / 60} min`;
  return `${seconds} s`;
}

export function amountOfOutput(bytes: number): string {
  if (bytes % (1024 * 1024) === 0) return `${bytes / (1024 * 1024)} MB`;
  if (bytes % 1024 === 0) return `${bytes / 1024} KB`;
  return `${bytes} bytes`;
}

export function limitText(card: RunCard): string | null {
  return card.limits ? `Stops at ${amountOfTime(card.limits.seconds)} or ${amountOfOutput(card.limits.output_bytes)} of output` : null;
}

export function runStatus(card: RunCard): RunStatus | null {
  switch (card.state) {
    case "waiting":
    case "closed":
      return null;
    case "starting":
    case "running":
      return { text: card.needs_typing ? "Running in a terminal" : "Running", tone: "working" };
    case "declined":
      return { text: "Declined", tone: "muted" };
    case "uncertain":
      return { text: card.end?.how === "uncertain" && card.end.reason ? `Outcome unknown: ${card.end.reason}` : "Outcome unknown", tone: "waiting" };
    case "ended":
      if (isCleanEnd(card)) return { text: "Ended cleanly", tone: "muted" };
      switch (card.end?.how) {
        case "exited":
          return { text: `Failed with exit ${card.end.code}`, tone: "danger" };
        case "signalled":
          return { text: "Stopped by a signal", tone: "danger" };
        case "time_limit":
          return { text: `Stopped at ${amountOfTime(card.end.seconds)}`, tone: "danger" };
        case "output_limit":
          return { text: `Stopped at ${amountOfOutput(card.end.bytes)} of output`, tone: "danger" };
        case "not_started":
          return { text: card.end.reason ? `Did not start: ${card.end.reason}` : "Did not start", tone: "danger" };
        default:
          return { text: "Ended", tone: "danger" };
      }
  }
}

export function terminalToClose(previous: readonly RunCard[], next: readonly RunCard[]): string[] {
  return next.flatMap((card) => {
    const before = previous.find((candidate) => candidate.id === card.id);
    const isNewlyClean = isCleanEnd(card) && (before === undefined || !isCleanEnd(before));
    return isNewlyClean && card.session_id ? [card.session_id] : [];
  });
}
