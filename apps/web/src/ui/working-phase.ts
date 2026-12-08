export type WorkingPhase =
  | { kind: "working"; word: string }
  | { kind: "compacting" }
  | { kind: "retrying"; attempt: number; limit: number; reason: string }
  | { kind: "stopping" };

export function workingLineText(phase: WorkingPhase): { word: string; note?: string } {
  switch (phase.kind) {
    case "working":
      return { word: phase.word };
    case "compacting":
      return { word: "Compacting" };
    case "retrying":
      return { word: "Retrying", note: `attempt ${phase.attempt} of ${phase.limit}, ${phase.reason}` };
    case "stopping":
      return { word: "Stopping" };
  }
}
