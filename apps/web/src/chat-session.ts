import type { Chat, ChatTakeover, ChatTurn, Project, QueuedMessage, SteeringOperation } from "./workspace-api";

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

export function ownerMessages(chat: Chat | undefined): readonly string[] {
  const texts = [...(chat?.turns ?? []), ...pendingMessages(chat)].map((message) => message.text).filter((text) => text.trim() !== "");
  return texts.filter((text, index) => text !== texts[index - 1]);
}

export function sendNowTarget(chat: Chat | undefined): string | null {
  const turn = findActiveTurn(chat);
  const steering = chat?.live_steering;
  return turn?.state === "running" && steering?.available && steering.turn_id === turn.id ? turn.id : null;
}

/** What the composer says about messages that wait: how many are queued, and,
 * while a turn is under way, that the agent takes no message during it. */
export function queueLine(chat: Chat | undefined): string | null {
  const count = pendingMessages(chat).length;
  const queued = count === 0 ? null : count === 1 ? "1 message queued" : `${count} messages queued`;
  const turn = findActiveTurn(chat);
  if (!turn || turn.state === "uncertain" || sendNowTarget(chat) !== null) return queued;
  const reason = chat?.live_steering?.turn_id === turn.id ? "the agent is not taking a message right now" : "this agent takes no message during a turn";
  return `${queued ?? "A message waits for this turn to end"}: ${reason}`;
}

const STEER_STATES_BY_URGENCY: readonly SteeringOperation["state"][] = ["uncertain", "rejected", "not_sent", "pending", "accepted"];

export function steerOutcome(chat: Chat | undefined): SteeringOperation["state"] | null {
  const states = chat?.live_steering?.operations.map((operation) => operation.state) ?? [];
  return STEER_STATES_BY_URGENCY.find((state) => states.includes(state)) ?? null;
}

export function projectOfChat(chat: Chat | undefined, projects: readonly Project[]): string | null {
  return projects.find((project) => project.cwd === chat?.cwd)?.id ?? null;
}

export function draftAfterSend(current: string, sent: string): string {
  return current.trim() === sent ? "" : current;
}

export function canSend(chat: Chat | undefined, draft: string, isConnected: boolean, isBusy: boolean): boolean {
  return chat !== undefined && isConnected && !isBusy && draft.trim().length > 0;
}

/** The newest turns, and how many older ones stay folded above them. */
export function windowTurns(turns: readonly ChatTurn[], windowSize: number): { visible: readonly ChatTurn[]; earlierCount: number } {
  const earlierCount = Math.max(0, turns.length - windowSize);
  return { visible: turns.slice(earlierCount), earlierCount };
}
