import type { ReleaseNote } from "../ui/help/help-content";
import { WhatsNewNote } from "../ui/help/whats-new-note";
import { noop } from "./fixtures";
import { StateGrid } from "./state-grid";
import { StateTile } from "./state-tile";

const NOTE: ReleaseNote = {
  version: "2.0.0",
  date: "2026-12-14",
  changes: [
    { title: "One CEO", line: "You talk to one CEO, and it sends goblins to do the work." },
    { title: "Command Center", line: "Anything that needs you waits there as one card." },
    { title: "Title count", line: "The window title counts the cards waiting for you." },
  ],
  next: ["Live agent qualification", "The macOS sandbox", "The phone's new pairing"],
};
const SINGLE: ReleaseNote = { version: "2.0.1", date: "2026-12-20", changes: [NOTE.changes[1]], next: [] };

const STATES: readonly { detail: string; note: ReleaseNote; index: number }[] = [
  { detail: "first change", note: NOTE, index: 0 },
  { detail: "a middle change", note: NOTE, index: 1 },
  { detail: "last change", note: NOTE, index: 2 },
  { detail: "coming next", note: NOTE, index: 3 },
  { detail: "one change", note: SINGLE, index: 0 },
];

export function WhatsNewStates() {
  return (
    <StateGrid title="What's new">
      {STATES.map(({ detail, note, index }) => (
        <StateTile key={detail} isBare icon="sparkle" name="What's new" detail={detail}>
          <WhatsNewNote note={note} index={index} onIndexChange={noop} onClose={noop} />
        </StateTile>
      ))}
    </StateGrid>
  );
}
