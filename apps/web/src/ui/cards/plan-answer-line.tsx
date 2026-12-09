import { Icon } from "../../Icon";

export type PlanAnswer = { state: "approved" | "declined"; note?: string } | { state: "revising"; proposer: string };

export function PlanAnswerLine({ answer }: { answer: PlanAnswer }) {
  if (answer.state === "revising") {
    return (
      <div role="status" className="grid gap-1">
        <span className="flex items-center gap-2 font-semibold">
          <Icon name="send" />
          Notes sent to the {answer.proposer}
        </span>
        <span className="text-muted">The {answer.proposer} will propose again</span>
      </div>
    );
  }
  return (
    <div role="status" className="grid gap-1">
      <span className={answer.state === "approved" ? "flex items-center gap-2 font-semibold text-working" : "flex items-center gap-2 font-semibold"}>
        <Icon name={answer.state === "approved" ? "check" : "close"} />
        {answer.state === "approved" ? "Approved" : "Declined"}
      </span>
      {answer.note && <span className="wrap-anywhere text-muted">{answer.note}</span>}
    </div>
  );
}
