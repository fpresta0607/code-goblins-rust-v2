import { Icon } from "../../Icon";
import { joinClasses } from "../join-classes";

export type PlanStep = { label: string; status: "done" | "current" | "pending"; priority?: "high" | "medium" | "low" };

export function PlanCard({ title, steps }: { title: string; steps: readonly PlanStep[] }) {
  const doneCount = steps.filter((step) => step.status === "done").length;
  return (
    <div className="grid gap-1">
      <div className="flex items-center gap-3">
        <span className="leading-snug font-semibold">{title}</span>
        <span role="img" aria-label={`${doneCount} of ${steps.length} done`} className="flex gap-1">
          {steps.map((step, index) => (
            <i key={index} className={joinClasses("h-2 w-3", step.status === "done" ? "bg-action" : "bg-tint")} />
          ))}
        </span>
        <span className="text-xs text-muted">{`${doneCount} of ${steps.length}`}</span>
      </div>
      <ul className="grid gap-1">
        {steps.map((step) => (
          <li
            key={step.label}
            className={joinClasses("flex items-center gap-2 pl-6 text-sm", step.status === "done" && "text-muted", step.status === "current" && "font-semibold")}
          >
            <span className="-ml-6 flex w-4 flex-none items-center">
              {step.status === "done" && <Icon name="check" className="text-working" />}
              {step.status === "current" && (
                <span role="img" aria-label="working" className="flex gap-1">
                  <i className="pip" />
                  <i className="pip" />
                  <i className="pip" />
                </span>
              )}
            </span>
            {step.label}
            {step.priority === "high" && step.status !== "done" && <span className="pl-2 text-xs font-normal text-muted">high priority</span>}
          </li>
        ))}
      </ul>
    </div>
  );
}
