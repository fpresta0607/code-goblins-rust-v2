import { questionCopy, type Decision } from "../decision-queue.ts";
import type { Asker, RunState } from "../owner-cards-api.ts";
import { toWords } from "../stream-items.ts";
import { memberForChat, nameOrRole, questMember, type CrewSources } from "./crew-model.ts";
import { entryTitle, hasVisibleCharacter, NEED_WORDS } from "./merge-train-model.ts";

export type DecisionSummary = { persona: string; title: string; detail: string };
export type WaitingLine = { text: string; note?: string };

export const RUN_WORDS: Readonly<Record<RunState, string>> = {
  waiting: "Asks to run a command",
  starting: "Runs a command",
  running: "Runs a command",
  ended: "A command failed",
  uncertain: "A command's end is unknown",
  declined: "A command was declined",
  closed: "A command was put away",
};

export function projectTitle(projectId: string, sources: Pick<CrewSources, "projects">): string {
  const name = sources.projects.find((project) => project.id === projectId)?.name;
  return name !== undefined && hasVisibleCharacter(name) ? name : projectId;
}

export function askedLine(decision: Decision): string {
  switch (decision.kind) {
    case "question":
      return questionCopy(decision.question.prompt).question;
    case "permission":
      return `Run ${decision.permission.title}`;
    case "approval":
      return toWords(decision.approval.tool);
    case "plan":
      return `Plan: ${decision.proposal.title}`;
    case "decision-model":
      return "Decision model change";
    case "landing":
      return `Landing: ${entryTitle(decision.landing.entry)}`;
    case "run":
      return decision.card.state === "waiting" ? "Run a command" : RUN_WORDS[decision.card.state];
    case "sign-in":
      return `Sign in ${decision.card.agent_name}`;
    case "key":
      return "Add a key";
    case "elicitation":
      return `Answer ${decision.card.agent_name}`;
    case "unreadable":
      return "A card that cannot be shown";
  }
}

export function waitingLine(queue: readonly Decision[]): WaitingLine | null {
  const [first] = queue;
  if (!first) return null;
  if (queue.length === 1) return { text: askedLine(first), note: "Waits in the Command Center" };
  return { text: `${queue.length} cards wait in the Command Center` };
}

export function speakerOf(askedBy: Asker, sources: CrewSources): { persona: string; name: string } {
  if (askedBy.role === "ceo") return { persona: "ceo", name: "CEO" };
  const member = memberForChat(askedBy.chat_id, sources);
  return member ? { persona: member.persona, name: nameOrRole(member) } : { persona: "general", name: "Goblin" };
}

/** Who a card is from and what it wants, from what the controller reports.
 * A question carries no asker, so it is named for its project and wears the neutral goblin. */
export function summarizeDecision(decision: Decision, sources: CrewSources): DecisionSummary {
  switch (decision.kind) {
    case "permission": {
      const member = memberForChat(decision.permission.chat_id, sources);
      return { persona: member?.persona ?? "general", title: member?.title ?? "Goblin", detail: "Asks to run a tool" };
    }
    case "question":
      return { persona: "general", title: projectTitle(decision.question.project_id, sources), detail: "Needs your call" };
    case "approval":
      return { persona: "general", title: projectTitle(decision.approval.project_id, sources), detail: "Asks to run a tool" };
    case "plan":
      return { persona: memberForChat(decision.proposal.chat_id, sources)?.persona ?? "general", title: decision.proposal.title, detail: "Proposes a plan" };
    case "decision-model":
      return { persona: "ceo", title: "CEO", detail: "Proposes a decision model change" };
    case "landing": {
      const { entry, need } = decision.landing;
      const task = sources.tasks.find((candidate) => candidate.id === entry.task_id);
      return { persona: task ? questMember(task, sources).persona : "general", title: entryTitle(entry), detail: NEED_WORDS[need] };
    }
    case "run": {
      const { card } = decision;
      const detail = RUN_WORDS[card.state];
      if (card.asked_by.role === "ceo") return { persona: "ceo", title: "CEO", detail };
      const member = memberForChat(card.asked_by.chat_id, sources);
      return { persona: member?.persona ?? "general", title: member?.title ?? projectTitle(card.project_id, sources), detail };
    }
    case "elicitation":
      return { persona: "general", title: decision.card.agent_name, detail: "Asks for input" };
    case "unreadable":
      return { persona: "general", title: "Goblins", detail: "A card cannot be shown" };
    case "sign-in":
      return { persona: "general", title: decision.card.agent_name, detail: decision.card.cause === "expired" ? "Sign-in expired" : "Needs a sign-in" };
    case "key": {
      const { card } = decision;
      if (card.asked_by.role === "ceo") return { persona: "ceo", title: "CEO", detail: "Needs a key" };
      const member = memberForChat(card.asked_by.chat_id, sources);
      return { persona: member?.persona ?? "general", title: member?.title ?? projectTitle(card.project_id, sources), detail: "Needs a key" };
    }
  }
}
