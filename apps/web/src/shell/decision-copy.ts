import type { Decision } from "../decision-queue.ts";
import { memberForChat, type CrewSources } from "./crew-model.ts";

export type DecisionSummary = { persona: string; title: string; detail: string };

/** Who a card is from and what it wants, from what the controller reports.
 * A question carries no asker, so it is named for its project and wears the neutral goblin. */
export function summarizeDecision(decision: Decision, sources: CrewSources): DecisionSummary {
  const projectName = (projectId: string) => sources.projects.find((project) => project.id === projectId)?.name ?? projectId;
  switch (decision.kind) {
    case "permission": {
      const member = memberForChat(decision.permission.chat_id, sources);
      return { persona: member?.persona ?? "general", title: member?.title ?? "Goblin", detail: "Asks to run a tool" };
    }
    case "question":
      return { persona: "general", title: projectName(decision.question.project_id), detail: "Needs your call" };
    case "approval":
      return { persona: "general", title: projectName(decision.approval.project_id), detail: "Asks to run a tool" };
    case "plan":
      return { persona: memberForChat(decision.proposal.chat_id, sources)?.persona ?? "general", title: decision.proposal.title, detail: "Proposes a plan" };
  }
}
