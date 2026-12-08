import { GallerySection } from "./gallery-section";
import { StateGrid } from "./state-grid";
import { FOLDERS, TERMINALS } from "./terminal-fixtures";
import { TerminalState } from "./terminal-state";

const RUNNING = { status: "ready", data: TERMINALS } as const;
const NONE = { status: "ready", data: [] } as const;

export function TerminalSection() {
  return (
    <GallerySection id="terminal" title="Terminal">
      <StateGrid title="Terminal states">
        <TerminalState detail="terminals" terminals={RUNNING} folders={FOLDERS} />
        <TerminalState detail="no terminals" terminals={NONE} folders={FOLDERS} />
        <TerminalState detail="starting" terminals={NONE} folders={FOLDERS} isStarting />
        <TerminalState detail="no projects" terminals={NONE} folders={[]} />
        <TerminalState detail="loading" terminals={{ status: "loading" }} folders={FOLDERS} />
        <TerminalState detail="error" terminals={{ status: "error", message: "The controller did not answer" }} folders={FOLDERS} />
        <TerminalState detail="start failed" terminals={RUNNING} folders={FOLDERS} failure="project directory: No such file or directory" />
      </StateGrid>
    </GallerySection>
  );
}
