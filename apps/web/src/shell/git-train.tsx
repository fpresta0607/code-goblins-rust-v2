import { Icon } from "../Icon";
import { emptyPanel } from "../ui/empty-panels";
import { EmptyState } from "../ui/empty-state";
import { PanelBody } from "../ui/panel-body";
import { MergeTrainList } from "../ui/train/merge-train-list";
import { GitSectionMenu } from "./git-section-menu";
import { trainGroups } from "./merge-train-model";
import { useShell } from "./shell-context";
import { TileFrame } from "./tile-frame";

export function GitTrain({ tileId }: { tileId: string }) {
  const { mergeTrains, crewSources, isPhone, tiles, newQuest } = useShell();
  const projectName = (projectId: string) => crewSources.projects.find((project) => project.id === projectId)?.name ?? projectId;
  const groups = trainGroups(mergeTrains.trains, crewSources.tasks, projectName, Date.now(), undefined, !isPhone);
  return (
    <TileFrame tileId={tileId} data-feature="git" lead={<Icon name="repo" />} name="Git" heading={<GitSectionMenu tileId={tileId} section="merge-train" />}>
      {groups.length === 0 ? (
        <EmptyState {...emptyPanel("merge-train", { "new-quest": newQuest })} />
      ) : (
        <PanelBody>
          <MergeTrainList
            hasHeading={false}
            groups={groups}
            removal={mergeTrains.removal}
            holdControl={isPhone ? undefined : mergeTrains.holdControl}
            onOpenQuest={(taskId) => tiles.open({ kind: "quests", questId: taskId }, tileId)}
            onRemove={mergeTrains.remove}
            onRetry={mergeTrains.retry}
          />
        </PanelBody>
      )}
    </TileFrame>
  );
}
