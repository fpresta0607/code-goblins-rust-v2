import { Icon, type IconName } from "../../Icon";

export type ReportLine = { id: string; icon: IconName; title: string; detail: string };

export function ReportRow({ line }: { line: ReportLine }) {
  return (
    <li className="flex items-start gap-3">
      <Icon name={line.icon} className="mt-1 flex-none text-muted" />
      <span className="min-w-0">
        <span className="block leading-snug font-semibold wrap-anywhere">{line.title}</span>
        <span className="block text-xs text-muted wrap-anywhere">{line.detail}</span>
      </span>
    </li>
  );
}
