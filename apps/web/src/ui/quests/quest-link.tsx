import type { QuestLinkView } from "./edit-types";

type QuestLinkProps = { quest: QuestLinkView; onOpen: (taskId: string) => void };

export function QuestLink({ quest, onOpen }: QuestLinkProps) {
  if (quest.title === null) return <span className="min-w-0 font-mono text-xs wrap-anywhere">{quest.taskId}</span>;
  return (
    <button type="button" onClick={() => onOpen(quest.taskId)} className="min-w-0 rounded-control text-left font-semibold text-working underline wrap-anywhere">
      <bdi>{quest.title}</bdi>
    </button>
  );
}
