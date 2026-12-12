import { MergeTrainList } from "../ui/train/merge-train-list";
import { trainGroups } from "./merge-train-model";
import { useShell } from "./shell-context";

export function CommandCenterTrain({ tileId }: { tileId: string }) {
  const { mergeTrains, crewSources, isPhone, tiles } = useShell();
  const projectName = (projectId: string) => crewSources.projects.find((project) => project.id === projectId)?.name ?? projectId;
  const groups = trainGroups(mergeTrains.trains, crewSources.tasks, projectName, Date.now());
  if (groups.length === 0) return null;
  return (
    <MergeTrainList
      groups={groups}
      removal={mergeTrains.removal}
      holdControl={isPhone ? undefined : mergeTrains.holdControl}
      onOpenQuest={(taskId) => tiles.open({ kind: "quests", questId: taskId }, tileId)}
      onRemove={mergeTrains.remove}
      onRetry={mergeTrains.retry}
    />
  );
}
