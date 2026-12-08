import { Icon } from "../../Icon";
import type { ProjectRule } from "../../settings-api";
import { joinClasses } from "../join-classes";
import { ruleFigure, type RuleTone } from "../rule-figure";

const TONE_CLASSES: Readonly<Record<RuleTone, string>> = { slipped: "text-danger", better: "text-working", same: "text-muted" };

export function RuleRow({ rule, projectName }: { rule: ProjectRule; projectName: string }) {
  const figure = ruleFigure(rule);
  return (
    <div className="flex items-center gap-3 p-2">
      <span className="min-w-0">
        <span className="block leading-snug font-semibold">{rule.name}</span>
        <span className="block text-xs text-muted">{projectName}</span>
      </span>
      <span className={joinClasses("ml-auto flex flex-none items-center gap-1 pl-2", TONE_CLASSES[figure.tone])}>
        {figure.tone === "slipped" && (
          <span role="img" aria-label="slipped" className="grid place-items-center">
            <Icon name="warning" />
          </span>
        )}
        {figure.text}
      </span>
    </div>
  );
}
