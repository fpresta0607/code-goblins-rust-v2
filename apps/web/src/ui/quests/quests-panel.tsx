import { Fragment } from "react";
import { CrewRow } from "../crew-row";
import { ListGroup } from "../list-group";
import type { Loadable } from "../loadable";
import { Loaded } from "../loaded";
import { PanelBody } from "../panel-body";
import { StateLine } from "../state-line";
import { QuestDetail } from "./quest-detail";
import type { ProjectRules, QuestDetailView, QuestRowView } from "./quest-types";
import { RuleRow } from "./rule-row";

type QuestsPanelProps = {
  quests: readonly QuestRowView[];
  openQuestId: string | null;
  openQuest: QuestDetailView | null;
  rules: Loadable<readonly ProjectRules[]>;
  failure?: string;
  initialCheckId?: string;
  onToggleQuest: (id: string) => void;
  onRetryChecks: () => void;
  onRetryRules: () => void;
};

export function QuestsPanel({ quests, openQuestId, openQuest, rules, failure, initialCheckId, onToggleQuest, onRetryChecks, onRetryRules }: QuestsPanelProps) {
  return (
    <PanelBody>
      <ListGroup label="Quests">
        {quests.length === 0 && !failure && <StateLine kind="note" text="No quests yet" />}
        {quests.map((quest) => {
          const isOpen = quest.id === openQuestId;
          return (
            <Fragment key={quest.id}>
              <CrewRow
                persona={quest.persona}
                state={quest.state}
                title={quest.title}
                detail={quest.detail}
                isOpen={isOpen}
                isExpanded={isOpen}
                onSelect={() => onToggleQuest(quest.id)}
              />
              {isOpen && openQuest && <QuestDetail key={quest.id} quest={openQuest} initialCheckId={initialCheckId} onRetryChecks={onRetryChecks} />}
            </Fragment>
          );
        })}
        {failure && <StateLine kind="error" text={failure} />}
      </ListGroup>
      {quests.length > 0 && (
        <ListGroup label="Rules" data-feature="quest-rules">
          <Loaded state={rules} unavailable="Rules are not reported yet" onRetry={onRetryRules}>
            {(projects) => {
              const rows = projects.flatMap((project) => project.rules.map((rule) => ({ rule, projectName: project.projectName })));
              return rows.length === 0 ? (
                <StateLine kind="note" text="No rules yet" />
              ) : (
                rows.map(({ rule, projectName }) => <RuleRow key={`${projectName}:${rule.id}`} rule={rule} projectName={projectName} />)
              );
            }}
          </Loaded>
        </ListGroup>
      )}
    </PanelBody>
  );
}
