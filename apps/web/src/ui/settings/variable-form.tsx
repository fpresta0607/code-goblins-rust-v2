import { useRef, useState } from "react";
import { Icon } from "../../Icon";
import { AgentMark } from "../agent-mark";
import { CardFoot } from "../cards/card-foot";
import { CheckOption } from "../cards/check-option";
import { FactList } from "../cards/fact-list";
import { mustBeSecret, variableNameProblem } from "../environment-rules";
import { Pick } from "../pick";
import { StateLine } from "../state-line";
import { TextButton } from "../text-button";
import type { VariableDraft } from "./settings-types";

type AgentChoice = { id: string; name: string; iconUrl?: string };

type VariableFormProps = {
  /** Fixed when changing a variable or answering a request. Typed when adding one. */
  name?: string;
  /** The plain value being changed. A secret never has one. */
  plainValue?: string;
  isSecret: boolean;
  /** A request for a secret: it cannot be saved as plain. */
  isSecretOnly?: boolean;
  /** A value is stored already, so an empty secret field keeps it. */
  hasStoredValue: boolean;
  agentIds: readonly string[];
  agents: readonly AgentChoice[];
  failure?: string;
  isBusy: boolean;
  shouldFocus: boolean;
  onSave: (draft: VariableDraft) => void;
  onCancel: () => void;
};

const FIELD_CLASSES = "flex h-control-lg items-center gap-2 rounded-control bg-sunk px-3 text-muted";
const INPUT_CLASSES = "min-w-0 flex-1 font-mono text-text placeholder:text-muted";

/** Asks for a variable's name, its value and whether it is a secret. The value stays in its field:
    only whether it must be a secret is kept in state. A sensitive name is always saved as a secret. */
export function VariableForm({ name, plainValue, isSecret, isSecretOnly = false, hasStoredValue, agentIds, agents, failure, isBusy, shouldFocus, onSave, onCancel }: VariableFormProps) {
  const valueRef = useRef<HTMLInputElement>(null);
  const [draftName, setDraftName] = useState("");
  const [isSecretChosen, setIsSecretChosen] = useState(isSecret);
  const [isSecretRequired, setIsSecretRequired] = useState(isSecretOnly || mustBeSecret(name ?? "", plainValue ?? ""));
  const [selectedAgentIds, setSelectedAgentIds] = useState(agentIds);
  const [problem, setProblem] = useState<string | null>(null);
  const variableName = name ?? draftName;
  const isSecretNow = isSecretRequired || isSecretChosen;

  const submit = () => {
    const value = valueRef.current?.value ?? "";
    const nameProblem = name === undefined ? variableNameProblem(draftName) : null;
    if (nameProblem) return setProblem(nameProblem);
    if (isSecretNow && value === "" && !hasStoredValue) return setProblem("Enter a value");
    setProblem(null);
    onSave({ name: variableName, isSecret: isSecretNow, value: isSecretNow && value === "" ? null : value, agentIds: selectedAgentIds });
  };
  const toggleAgent = (agentId: string) =>
    setSelectedAgentIds((current) => (current.includes(agentId) ? current.filter((selected) => selected !== agentId) : [...current, agentId]));
  const shownProblem = problem ?? failure;

  return (
    <form
      aria-label={name ? `Change ${name}` : "Add a variable"}
      onSubmit={(event) => {
        event.preventDefault();
        submit();
      }}
      className="flex gap-3 pb-2"
    >
      <span className="mx-1 w-icon-lg flex-none" />
      <div className="grid min-w-0 flex-1 gap-2">
        {name === undefined && (
          <div className={FIELD_CLASSES}>
            <Icon name="edit" className="flex-none" />
            <input
              aria-label="Name"
              placeholder="NAME"
              value={draftName}
              autoFocus={shouldFocus}
              autoComplete="off"
              spellCheck={false}
              onChange={(event) => {
                setDraftName(event.target.value);
                setIsSecretRequired(isSecretOnly || mustBeSecret(event.target.value, valueRef.current?.value ?? ""));
              }}
              className={INPUT_CLASSES}
            />
          </div>
        )}
        <div className={FIELD_CLASSES}>
          <Icon name={isSecretNow ? "lock" : "terminal"} className="flex-none" />
          <input
            ref={valueRef}
            type={isSecretNow ? "password" : "text"}
            aria-label="Value"
            placeholder={isSecretNow && hasStoredValue ? "New value" : "Value"}
            defaultValue={plainValue}
            autoFocus={shouldFocus && name !== undefined}
            autoComplete="off"
            spellCheck={false}
            onInput={(event) => setIsSecretRequired(isSecretOnly || mustBeSecret(variableName, event.currentTarget.value))}
            className={INPUT_CLASSES}
          />
        </div>
        {isSecretRequired ? (
          <FactList facts={[{ icon: "lock", text: "Saved as a secret" }]} />
        ) : (
          <CheckOption label="Secret" hint="masked, kept in the keychain" isChecked={isSecretChosen} onToggle={() => setIsSecretChosen((current) => !current)} />
        )}
        {agents.length > 0 && (
          <div role="group" aria-label="Only for" className="flex flex-wrap items-center gap-1">
            <span className="pr-1 text-xs text-muted">Only for</span>
            {agents.map((agent) => (
              <Pick
                key={agent.id}
                lead={<AgentMark id={agent.id} iconUrl={agent.iconUrl} />}
                label="Only for"
                value={agent.name}
                isActive={selectedAgentIds.includes(agent.id)}
                onClick={() => toggleAgent(agent.id)}
              />
            ))}
          </div>
        )}
        {shownProblem && <StateLine kind="error" text={shownProblem} />}
        <CardFoot>
          <TextButton onClick={onCancel}>Cancel</TextButton>
          <span className="flex-1" />
          <TextButton disabled={isBusy} onClick={submit}>
            Save
          </TextButton>
        </CardFoot>
      </div>
    </form>
  );
}
