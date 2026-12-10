import { CrewRow } from "../crew-row";
import { ListGroup } from "../list-group";
import { Loaded } from "../loaded";
import { PanelBody } from "../panel-body";
import { StateLine } from "../state-line";
import type { Loadable } from "../loadable";
import type { QuestRouteView } from "../quest-route-rules";
import type { QuestWorkView } from "./edit-types";
import { QuestDetail } from "./quest-detail";
import type { QuestDetailView, QuestGroupView } from "./quest-types";
import { RuleRow } from "./rule-row";

type QuestsPanelProps = {
  groups: readonly QuestGroupView[];
  openQuestId: string | null;
  openQuest: QuestDetailView | null;
  openWork: QuestWorkView | null;
  openRoute: Loadable<QuestRouteView> | null;
  failure?: string;
  initialCheckId?: string;
  onToggleQuest: (id: string) => void;
  onRetryChecks: () => void;
  onRetryRules: () => void;
  onOpenQuest: (taskId: string) => void;
  onDecideOverlap: (overlapId: string, continues: string, reason: string) => void;
  onRetryEdits: () => void;
  onRetryRoute: () => void;
};

export function QuestsPanel({ groups, openQuestId, openQuest, openWork, openRoute, failure, initialCheckId, onToggleQuest, onRetryChecks, onRetryRules, onOpenQuest, onDecideOverlap, onRetryEdits, onRetryRoute }: QuestsPanelProps) {
  const questRows = (group: QuestGroupView) =>
    group.quests.flatMap((quest) => {
      const isOpen = quest.id === openQuestId;
      const row = (
        <CrewRow
          key={quest.id}
          persona={quest.persona}
          state={quest.state}
          title={quest.title}
          label={quest.label}
          detail={quest.detail}
          isOpen={isOpen}
          isExpanded={isOpen}
          onSelect={() => onToggleQuest(quest.id)}
        />
      );
      const detail = openQuest && (
        <QuestDetail
          key={`${quest.id}:detail`}
          quest={openQuest}
          work={openWork}
          route={openRoute}
          initialCheckId={initialCheckId}
          onRetryChecks={onRetryChecks}
          onOpenQuest={onOpenQuest}
          onDecideOverlap={onDecideOverlap}
          onRetryEdits={onRetryEdits}
          onRetryRoute={onRetryRoute}
        />
      );
      return isOpen && detail ? [row, detail] : [row];
    });

  return (
    <PanelBody>
      {groups.length === 0 && !failure && <StateLine kind="note" text="No quests yet" />}
      {groups.map((group) =>
        group.name === null ? (
          <div key={group.id} className="grid gap-1">
            {questRows(group)}
          </div>
        ) : (
          <ListGroup key={group.id} label={group.name} data-feature="quest-project">
            {questRows(group)}
            {group.rules && (
              <div className="pt-2">
                <ListGroup label="Rules" data-feature="quest-rules">
                  <Loaded state={group.rules} unavailable="Rules are not reported yet" onRetry={onRetryRules}>
                    {(rules) => (rules.length === 0 ? <StateLine kind="note" text="No rules yet" /> : rules.map((rule) => <RuleRow key={rule.id} rule={rule} />))}
                  </Loaded>
                </ListGroup>
              </div>
            )}
          </ListGroup>
        ),
      )}
      {failure && <StateLine kind="error" text={failure} />}
    </PanelBody>
  );
}
