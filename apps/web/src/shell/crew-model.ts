import { currentStep } from "../chat-activity.ts";
import { projectForChat, roleForChat, roleForStage, ROLE_LABEL, sessionActivity, type CrewRole } from "../session-identity.ts";
import type { GoblinState } from "../ui/goblin-art.ts";
import type { MentionGoblin } from "../ui/goblin-mentions.ts";
import type { Chat, CeoBinding, Project, TaskRecord } from "../workspace-api";
import { isHeld } from "./overlap-model.ts";
import type { SquareFace } from "./shows-model.ts";

export type CrewMember = {
  id: string;
  chatId: string | null;
  questId: string | null;
  persona: string;
  state: GoblinState;
  title: string;
  goblinName: string | null;
  roleName: string;
  repository: string | null;
  harness: string | null;
};

export type CrewSources = {
  chats: readonly Chat[];
  tasks: readonly TaskRecord[];
  projects: readonly Project[];
  ceo: CeoBinding | null;
  waitingChatIds: readonly string[];
  isFresh: boolean;
  nowMs: number;
};

// A finished goblin with no quest stays in the crew for a day; the launcher finds older ones.
export const RECENT_WINDOW_MS = 24 * 60 * 60 * 1000;
const WORKING_TASK_STATES: readonly string[] = ["preparing", "planning", "implementing", "verifying", "repairing", "reviewing", "cancelling"];

export function personaForRole(role: CrewRole): string {
  return role === "neutral" ? "general" : role;
}

export function nameOrRole(member: Pick<CrewMember, "goblinName" | "roleName">): string {
  return member.goblinName ?? member.roleName;
}

export function crewLabel(member: Pick<CrewMember, "title" | "goblinName" | "roleName" | "repository">): string {
  return [member.title, member.goblinName, member.roleName, member.repository].filter((part) => part !== null).join(", ");
}

/** A goblin's state as the controller reports it. Stale data never looks busy. */
export function chatState(chat: Chat, isFresh: boolean, isWaiting: boolean): GoblinState {
  if (!isFresh) return "idle";
  if (isWaiting) return "waiting";
  switch (sessionActivity(chat, true)) {
    case "Working":
    case "Terminal active":
    case "Stopping":
      return "working";
    case "Needs inspection":
      return "waiting";
    case "Failed":
      return "failed";
    case "Idle":
      return chat.turns.at(-1)?.state === "completed" ? "done" : "idle";
    default:
      return "idle";
  }
}

export function questState(task: Pick<TaskRecord, "state" | "waiting_reason">, goblinState: GoblinState | null, isFresh: boolean): GoblinState {
  if (!isFresh) return "idle";
  if (isHeld(task.waiting_reason) || goblinState === "waiting" || task.state === "uncertain") return "waiting";
  if (task.state === "needs_attention") return "failed";
  if (task.state === "ready") return "done";
  if (WORKING_TASK_STATES.includes(task.state)) return "working";
  return "idle";
}

function latestGoblinStep(task: TaskRecord, chatId?: string): TaskRecord["steps"][number] | undefined {
  let latest: TaskRecord["steps"][number] | undefined;
  for (const step of task.steps) {
    if (step.chat_id && (chatId === undefined || step.chat_id === chatId)) latest = step;
  }
  return latest;
}

export function isQuestInPlay(task: Pick<TaskRecord, "state" | "cleanup">): boolean {
  return task.state !== "cancelled" && task.cleanup !== "removed";
}

function stageRole(step: TaskRecord["steps"][number] | undefined): CrewRole {
  return step ? roleForStage(step.kind) : "neutral";
}

export function questMember(task: TaskRecord, sources: CrewSources): CrewMember {
  const role = stageRole(task.steps.at(-1));
  const step = latestGoblinStep(task);
  const chat = sources.chats.find((candidate) => candidate.id === step?.chat_id);
  const goblinState = chat ? chatState(chat, sources.isFresh, sources.waitingChatIds.includes(chat.id)) : null;
  return {
    id: `quest:${task.id}`,
    chatId: chat?.id ?? null,
    questId: task.id,
    persona: personaForRole(role),
    state: questState(task, goblinState, sources.isFresh),
    title: task.title,
    goblinName: chat?.name ?? null,
    roleName: ROLE_LABEL[role],
    repository: sources.projects.find((project) => project.id === task.project_id)?.name ?? null,
    harness: chat?.kind ?? null,
  };
}

function goblinMember(chat: Chat, sources: CrewSources, quest: TaskRecord | undefined): CrewMember {
  const role = quest ? stageRole(latestGoblinStep(quest, chat.id)) : roleForChat(chat.id, sources.ceo, sources.tasks);
  const isHeldHere = quest && isHeld(quest.waiting_reason) && latestGoblinStep(quest)?.chat_id === chat.id;
  const project = quest ? sources.projects.find((candidate) => candidate.id === quest.project_id) : projectForChat(chat, [...sources.projects]);
  return {
    id: `goblin:${chat.id}`,
    chatId: chat.id,
    questId: quest?.id ?? null,
    persona: personaForRole(role),
    state: chatState(chat, sources.isFresh, isHeldHere || sources.waitingChatIds.includes(chat.id)),
    title: quest?.title ?? (chat.title || "Untitled"),
    goblinName: role === "ceo" ? null : (chat.name ?? null),
    roleName: ROLE_LABEL[role],
    repository: project?.name ?? null,
    harness: chat.kind,
  };
}

export function buildCrew(sources: CrewSources): CrewMember[] {
  const rows: { createdAtMs: number; member: CrewMember }[] = [];
  const chatIds = new Set(sources.chats.map((chat) => chat.id));
  const questByChat = new Map<string, TaskRecord>();
  for (const quest of sources.tasks) {
    if (!isQuestInPlay(quest)) continue;
    let hasSession = false;
    for (const { chat_id } of quest.steps) {
      if (!chat_id || !chatIds.has(chat_id)) continue;
      hasSession = true;
      if (!questByChat.has(chat_id)) questByChat.set(chat_id, quest);
    }
    if (!hasSession) rows.push({ createdAtMs: quest.created_at_ms, member: questMember(quest, sources) });
  }
  for (const chat of sources.chats) {
    if (chat.id === sources.ceo?.chat_id) continue;
    const quest = questByChat.get(chat.id);
    if (!quest && sources.nowMs - chat.updated_at_ms >= RECENT_WINDOW_MS) {
      const activity = sessionActivity(chat, true);
      if (activity === "Idle" || activity === "Cancelled") continue;
    }
    rows.push({ createdAtMs: chat.created_at_ms, member: goblinMember(chat, sources, quest) });
  }
  return rows.sort((a, b) => b.createdAtMs - a.createdAtMs || a.member.id.localeCompare(b.member.id)).map((row) => row.member);
}

/** How one conversation reads as a crew row, whether or not the crew still lists it. */
export function memberForChat(chatId: string, sources: CrewSources): CrewMember | null {
  const chat = sources.chats.find((candidate) => candidate.id === chatId);
  if (!chat) return null;
  const quest = sources.tasks.find((task) => isQuestInPlay(task) && task.steps.some((step) => step.chat_id === chatId));
  return goblinMember(chat, sources, chatId === sources.ceo?.chat_id ? undefined : quest);
}

export type CrewSquare = { member: CrewMember & { chatId: string }; face: SquareFace | null; step: string | null };

export function crewSquares(crew: readonly CrewMember[], chats: readonly Chat[], faces: ReadonlyMap<string, SquareFace | null>): CrewSquare[] {
  const chatsById = new Map(chats.map((chat) => [chat.id, chat]));
  return [...crew].reverse().flatMap((member) => {
    const chat = member.chatId === null ? undefined : chatsById.get(member.chatId);
    return chat ? [{ member: { ...member, chatId: chat.id }, face: faces.get(chat.id) ?? null, step: currentStep(chat) }] : [];
  });
}

export function mentionGoblins(crew: readonly CrewMember[]): MentionGoblin[] {
  return crew.flatMap((member) => (member.chatId !== null && member.goblinName !== null ? [{ chatId: member.chatId, name: member.goblinName, quest: member.title, persona: member.persona }] : []));
}

export function ceoState(chat: Chat | undefined, isFresh: boolean, isWaiting: boolean): GoblinState {
  if (!chat) return "idle";
  const state = chatState(chat, isFresh, isWaiting);
  return state === "done" ? "idle" : state;
}
