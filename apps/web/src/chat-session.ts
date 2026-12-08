import type { Chat, ChatTakeover, ChatTurn, QueuedMessage } from "./workspace-api";

const UNSETTLED_STATES: readonly string[] = ["queued", "running", "cancelling", "uncertain"];
export const TURN_WINDOW = 30;

export type StopTarget = { kind: "turn"; turnId: string } | { kind: "takeover"; operationId: string };

export function findActiveTurn(chat: Chat | undefined): ChatTurn | undefined {
  return chat?.turns.find((turn) => UNSETTLED_STATES.includes(turn.state));
}

export function findActiveTakeover(chat: Chat | undefined): ChatTakeover | undefined {
  return chat?.takeovers?.find((takeover) => UNSETTLED_STATES.includes(takeover.state));
}

export function pendingMessages(chat: Chat | undefined): readonly QueuedMessage[] {
  return chat?.message_queue?.filter((message) => message.state === "pending") ?? [];
}

/** What a stop would cancel. An uncertain turn or handoff needs inspection, not another request. */
export function stopTarget(chat: Chat | undefined): StopTarget | null {
  const turn = findActiveTurn(chat);
  if (turn && turn.state !== "uncertain") return { kind: "turn", turnId: turn.id };
  const takeover = findActiveTakeover(chat);
  if (takeover && takeover.state !== "uncertain") return { kind: "takeover", operationId: takeover.operation_id };
  return null;
}

export function canSend(chat: Chat | undefined, draft: string, isConnected: boolean, isBusy: boolean): boolean {
  return chat !== undefined && isConnected && !isBusy && draft.trim().length > 0;
}

/** The newest turns, and how many older ones stay folded above them. */
export function windowTurns(turns: readonly ChatTurn[], windowSize: number): { visible: readonly ChatTurn[]; earlierCount: number } {
  const earlierCount = Math.max(0, turns.length - windowSize);
  return { visible: turns.slice(earlierCount), earlierCount };
}
