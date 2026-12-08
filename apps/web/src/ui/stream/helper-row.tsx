import type { GoblinState } from "../goblin-art";
import { Goblin } from "../goblin";
import { StateMark } from "../state-mark";
import { ACTION_ROW_CLASSES, actionRowClasses } from "./action-row";

type HelperRowProps = {
  persona: string;
  state: GoblinState;
  name: string;
  task: string;
  /** Opens the helper's session. Absent where that session cannot be opened. */
  onOpen?: () => void;
};

export function HelperRow({ persona, state, name, task, onOpen }: HelperRowProps) {
  const row = (
    <>
      <Goblin persona={persona} state={state} size="sm" />
      <span className="font-semibold">{name}</span>
      <span className="min-w-0 text-muted">{task}</span>
      <span className="ml-auto grid place-items-center pl-2">
        <StateMark state={state} />
      </span>
    </>
  );
  // A row with nothing behind it is not a control.
  if (!onOpen) return <div className={ACTION_ROW_CLASSES}>{row}</div>;
  return (
    <button type="button" onClick={onOpen} className={actionRowClasses(false)}>
      {row}
    </button>
  );
}
