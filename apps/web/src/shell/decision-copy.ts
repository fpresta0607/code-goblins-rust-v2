import { questionCopy, type Decision } from "../decision-queue.ts";
import type { Asker } from "../owner-cards-api.ts";
import { toWords } from "../stream-items.ts";
import { memberForChat, nameOrRole, questMember, type CrewSources } from "./crew-model.ts";
import { entryTitle, hasVisibleCharacter, NEED_WORDS } from "./merge-train-model.ts";

export type DecisionSummary = { persona: string; title: string; detail: string };
export type WaitingLine = { text: string; note?: string };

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
    case "event": {
      const { card } = decision;
      switch (card.kind) {
        case "review": return `Review: ${card.title}`;
        case "shipped": return `Shipped: ${card.title}`;
        case "update_ready": return `Update ready: ${card.name}`;
        case "ceo_stopped": return "CEO stopped";
      }
    }
    case "landing":
      return `Landing: ${entryTitle(decision.landing.entry)}`;
    case "sign-in":
      return `Sign in ${decision.card.agent_name}`;
    case "key":
      return "Add a key";
    case "elicitation":
      return `Answer ${decision.card.agent_name}`;
    case "spend":
      return `Spend on ${decision.card.provider_name}`;
    case "budget":
      return `${decision.card.kind === "missing_acceptance_checks" ? "Missing acceptance checks" : "Repairs used up"}: ${decision.card.title}`;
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

/** Who a card is from and what it wants, from what the controller reports. */
export function summarizeDecision(decision: Decision, sources: CrewSources): DecisionSummary {
  switch (decision.kind) {
    case "permission": {
      const member = memberForChat(decision.permission.chat_id, sources);
      return { persona: member?.persona ?? "general", title: member?.title ?? "Goblin", detail: "Asks to run a tool" };
    }
    case "question": {
      const member = decision.question.chat_id && memberForChat(decision.question.chat_id, sources);
      return { persona: member ? member.persona : "general", title: member ? nameOrRole(member) : projectTitle(decision.question.project_id, sources), detail: "Needs your call" };
    }
    case "event": {
      const { card } = decision;
      if (card.kind === "ceo_stopped") return { persona: "ceo", title: "CEO", detail: "CEO stopped" };
      if (card.kind === "update_ready") return { persona: "general", title: card.name, detail: "Update ready" };
      const task = sources.tasks.find((item) => item.id === card.task_id);
      return { persona: task ? questMember(task, sources).persona : "general", title: card.title, detail: card.kind === "review" ? "Ready for review" : "Quest shipped" };
    }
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
    case "elicitation":
      return { persona: "general", title: decision.card.agent_name, detail: "Asks for input" };
    case "spend": {
      const member = memberForChat(decision.card.chat_id, sources);
      return { persona: member?.persona ?? "general", title: member?.title ?? decision.card.quest, detail: "Asks to spend on a key" };
    }
    case "budget": {
      const task = sources.tasks.find((candidate) => candidate.id === decision.card.task_id);
      return { persona: task ? questMember(task, sources).persona : "general", title: decision.card.title, detail: decision.card.kind === "missing_acceptance_checks" ? "Planning stopped" : "Its repairs are used up" };
    }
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
