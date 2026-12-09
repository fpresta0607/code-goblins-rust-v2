import { Icon, type IconName } from "../../Icon";
import { Goblin } from "../goblin";

export type ReportGoblin = { persona: string; name: string };

export type ReportLine = { id: string; icon: IconName; title: string; detail: string; goblin: ReportGoblin | null };

export function ReportRow({ line }: { line: ReportLine }) {
  return (
    <li className="flex items-start gap-3">
      <Icon name={line.icon} className="mt-1 flex-none text-muted" />
      {line.goblin ? <Goblin persona={line.goblin.persona} state="idle" size="sm" /> : <span className="size-portrait-sm flex-none" />}
      <span className="min-w-0">
        <span className="block leading-snug font-semibold wrap-anywhere">{line.title}</span>
        <span className="block text-xs text-muted wrap-anywhere">{line.detail}</span>
      </span>
    </li>
  );
}
