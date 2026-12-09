import { useState } from "react";
import { Icon } from "../../Icon";
import type { Ceiling, Decision, DecisionModel } from "../../decision-model-api";
import { AccountLine } from "../cards/account-line";
import { CheckOption } from "../cards/check-option";
import { briefsSent, failureMoment, grantedDetail, grantedProjects, projectNames, providerName } from "../decision-model-rules";
import { reasonName } from "../decision-reasons";
import { ListGroup } from "../list-group";
import type { Loadable } from "../loadable";
import { Loaded } from "../loaded";
import { NameText } from "../name-text";
import { StateLine } from "../state-line";
import { ModelCapRow } from "./model-cap-row";
import { ModelCeilingRow } from "./model-ceiling-row";
import { ModelChoiceRow } from "./model-choice-row";
import { ModelDecisionRow } from "./model-decision-row";
import { ModelSwitchRow } from "./model-switch-row";
import { SendConfirm } from "./send-confirm";

type Confirming = { kind: "on"; seen: string } | { kind: "grant"; projectId: string; seen: string };

export type DecisionModelActions = {
  onSetEnabled: (isEnabled: boolean) => void;
  onChooseModel: (modelId: string | null) => void;
  onSetCap: (cap: number) => void;
  onSetCeiling: (ceiling: Ceiling | null) => void;
  onSetGranted: (projectId: string, isGranted: boolean) => void;
  onRetry: () => void;
};

export type DecisionModelSectionProps = {
  model: Loadable<DecisionModel>;
  decisions: Loadable<readonly Decision[]>;
  isBusy: boolean;
  failure: string | null;
  staleError: string;
  timeZone?: string;
  actions: DecisionModelActions;
};

export function DecisionModelSection({ model, decisions, isBusy, failure, staleError, timeZone, actions }: DecisionModelSectionProps) {
  const [confirming, setConfirming] = useState<Confirming | null>(null);
  if (model.status === "loading" || model.status === "unavailable") return null;
  if (model.status === "error") {
    return (
      <ListGroup label="Decision model" data-feature="settings-decision-model">
        <StateLine kind="error" text={model.message} onRetry={actions.onRetry} />
      </ListGroup>
    );
  }
  const settings = model.data;
  const provider = providerName(settings);
  const names = projectNames(settings.projects);
  const granted = grantedProjects(settings);
  const destination = [settings.enabled, settings.provider?.id ?? null, settings.provider?.name ?? null, settings.model?.id ?? null];
  const grantedSeen = JSON.stringify([...destination, settings.projects.filter((project) => project.may_send).map((project) => [project.id, project.name])]);
  const projectSeen = (projectId: string) => {
    const project = settings.projects.find((candidate) => candidate.id === projectId);
    return project ? JSON.stringify([...destination, project.name, project.may_send]) : null;
  };
  const confirmSeen = confirming && (confirming.kind === "on" ? grantedSeen : projectSeen(confirming.projectId));
  if (confirming && confirmSeen !== confirming.seen) setConfirming(null);
  const confirm = (next: () => void) => () => {
    setConfirming(null);
    next();
  };
  const pressSwitch = () => {
    if (settings.enabled) actions.onSetEnabled(false);
    else if (settings.provider === null) return;
    else if (granted.length > 0) setConfirming({ kind: "on", seen: grantedSeen });
    else actions.onSetEnabled(true);
  };
  return (
    <ListGroup label="Decision model" data-feature="settings-decision-model">
      {staleError && <StateLine kind="error" text={staleError} onRetry={actions.onRetry} />}
      <ModelSwitchRow model={settings} isBusy={isBusy} onPress={pressSwitch} />
      {confirming?.kind === "on" && (
        <SendConfirm line={briefsSent(granted, provider)} confirmLabel="Turn on" isBusy={isBusy} onConfirm={confirm(() => actions.onSetEnabled(true))} onCancel={() => setConfirming(null)} />
      )}
      <ModelChoiceRow model={settings} isBusy={isBusy} onChoose={actions.onChooseModel} />
      <ModelCapRow model={settings} isBusy={isBusy} timeZone={timeZone} onSetCap={actions.onSetCap} />
      <ModelCeilingRow model={settings} isBusy={isBusy} onSetCeiling={actions.onSetCeiling} />
      {settings.last_failure && (
        <AccountLine
          lead={<Icon name="warning" className="mx-1 size-icon-lg text-danger" />}
          name={reasonName(settings.last_failure.reason)}
          detail={failureMoment(settings.last_failure.at_ms, timeZone)}
        />
      )}
      {failure && <StateLine kind="error" text={failure} />}
      <div className="grid gap-4 pt-2">
        <ListGroup label="Briefs from">
          {settings.projects.length === 0 && <StateLine kind="note" text="No projects yet" />}
          {settings.projects.map((project) => (
            <div key={project.id} className="grid gap-1">
              <CheckOption
                label={<NameText name={names.get(project.id) ?? { name: project.name }} />}
                hint={grantedDetail(project, timeZone)}
                isChecked={project.may_send}
                onToggle={() => (project.may_send ? actions.onSetGranted(project.id, false) : setConfirming({ kind: "grant", projectId: project.id, seen: projectSeen(project.id) ?? "" }))}
              />
              {confirming?.kind === "grant" && confirming.projectId === project.id && (
                <SendConfirm
                  line={briefsSent([names.get(project.id) ?? { name: project.name }], provider)}
                  confirmLabel="Grant"
                  isBusy={isBusy}
                  onConfirm={confirm(() => actions.onSetGranted(project.id, true))}
                  onCancel={() => setConfirming(null)}
                />
              )}
            </div>
          ))}
        </ListGroup>
        <ListGroup label="Last decisions">
          <Loaded state={decisions} unavailable="Decisions are not reported yet" onRetry={actions.onRetry}>
            {(list) => (list.length === 0 ? <StateLine kind="note" text="No decisions yet" /> : list.map((decision) => <ModelDecisionRow key={decision.call_id} decision={decision} />))}
          </Loaded>
        </ListGroup>
      </div>
    </ListGroup>
  );
}
