import { Fragment } from "react";
import { Icon } from "../../Icon";
import type { ScopedVariable } from "../../settings-api";
import { AccountLine } from "../cards/account-line";
import { variableDetail } from "../environment-rules";
import { RemoveButton } from "../remove-button";
import { SECRET_MASK } from "../secret-mask";
import { TextButton } from "../text-button";

type VariableRowProps = {
  variable: ScopedVariable;
  agentNames: Readonly<Record<string, string>>;
  onChange: () => void;
  onRemove: () => void;
};

/** One variable: its name, then its plain value or the fixed mask of a secret, and who receives it.
    One a project gets from all projects can be changed for the project but not removed from it.
    A long name breaks after an underscore or the equals sign before it breaks inside a word. */
export function VariableRow({ variable, agentNames, onChange, onRemove }: VariableRowProps) {
  const words = variable.name.split("_");
  return (
    <AccountLine
      lead={<Icon name={variable.is_secret ? "lock" : "terminal"} className="mx-1 size-icon-lg text-muted" />}
      name={
        <>
          {words.map((word, index) => (
            <Fragment key={index}>
              {word}
              {index < words.length - 1 ? "_" : "="}
              <wbr />
            </Fragment>
          ))}
          {variable.is_secret ? SECRET_MASK : variable.value}
        </>
      }
      detail={variableDetail(variable, agentNames)}
    >
      <TextButton aria-label={`Change ${variable.name}`} onClick={onChange}>
        Change
      </TextButton>
      {!variable.inherited_from && <RemoveButton label={`Remove ${variable.name}`} onRemove={onRemove} />}
    </AccountLine>
  );
}
