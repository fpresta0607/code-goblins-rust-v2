import type { Loadable } from "../ui/loadable";
import { TerminalPicker } from "../ui/terminal/terminal-picker";
import type { TerminalRowView } from "../ui/terminal/terminal-types";
import { noop } from "./fixtures";
import { StateTile } from "./state-tile";

type TerminalStateProps = {
  detail: string;
  terminals: Loadable<readonly TerminalRowView[]>;
  folders: readonly TerminalRowView[];
  isStarting?: boolean;
  failure?: string;
};

export function TerminalState({ detail, terminals, folders, isStarting = false, failure }: TerminalStateProps) {
  return (
    <StateTile isBare icon="terminal" name="Terminal" detail={detail}>
      <TerminalPicker terminals={terminals} folders={folders} isStarting={isStarting} failure={failure} onAddProject={noop} onAttach={noop} onStart={noop} onRetry={noop} />
    </StateTile>
  );
}
