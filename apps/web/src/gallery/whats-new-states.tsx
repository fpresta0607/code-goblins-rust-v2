import type { ReleaseNote } from "../ui/help/help-content";
import { WhatsNewNote } from "../ui/help/whats-new-note";
import { noop } from "./fixtures";
import { StateGrid } from "./state-grid";
import { StateTile } from "./state-tile";

const NOTE: ReleaseNote = {
  version: "2.0.0",
  lines: [
    "You talk to one CEO, and it sends goblins to do the work.",
    "Anything that needs you waits in the Command Center as one card.",
    "The window title counts the cards waiting for you.",
  ],
};

export function WhatsNewStates() {
  return (
    <StateGrid title="What's new">
      <StateTile isBare icon="sparkle" name="What's new" detail="after an update">
        <WhatsNewNote note={NOTE} onClose={noop} />
      </StateTile>
    </StateGrid>
  );
}
