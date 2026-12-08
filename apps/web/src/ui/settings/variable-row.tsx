import { Icon } from "../../Icon";
import type { ScopedVariable } from "../../settings-api";
import { AccountLine } from "../cards/account-line";
import { variableDetail } from "../environment-rules";
import { RemoveButton } from "../remove-button";
import { SECRET_MASK } from "../secret-mask";
import { TextButton } from "../text-button";

/** A zero-width space: a long line breaks after the equals sign before it breaks inside a word. */
const BREAK_HERE = String.fromCharCode(0x200b);

type VariableRowProps = {
  variable: ScopedVariable;
  agentNames: Readonly<Record<string, string>>;
  onChange: () => void;
  onRemove: () => void;
};

/** One variable: its name, then its plain value or the fixed mask of a secret, and who receives it.
    One a project gets from all projects can be changed for the project but not removed from it. */
export function VariableRow({ variable, agentNames, onChange, onRemove }: VariableRowProps) {
  return (
    <AccountLine
      lead={<Icon name={variable.is_secret ? "lock" : "terminal"} className="mx-1 size-icon-lg text-muted" />}
      name={`${variable.name}=${BREAK_HERE}${variable.is_secret ? SECRET_MASK : variable.value}`}
      detail={variableDetail(variable, agentNames)}
    >
      <TextButton aria-label={`Change ${variable.name}`} onClick={onChange}>
        Change
      </TextButton>
      {!variable.inherited_from && <RemoveButton label={`Remove ${variable.name}`} onRemove={onRemove} />}
    </AccountLine>
  );
}
