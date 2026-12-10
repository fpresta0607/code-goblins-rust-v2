import { CommandCard } from "../ui/cards/command-card";
import { noop } from "./fixtures";
import { GalleryGroup } from "./gallery-group";

const BUILD = {
  persona: "ceo",
  asker: "CEO",
  speaker: "CEO",
  program: "/usr/bin/npm",
  argv: ["npm", "run", "build", "--", "--mode", "production"],
  place: "Atlas",
  folder: "/projects/atlas",
  why: "Check the site builds before the landing",
  changes: "Writes the dist folder",
  notice: "Files this command reads are not checked",
  limit: "Stops at 10 min or 1 MB of output",
};

const SIGN_IN = {
  persona: "operations",
  asker: "Login tests",
  speaker: "Pip",
  program: "/usr/bin/gh",
  argv: ["gh", "auth", "login", "--web"],
  place: "Atlas",
  folder: "/projects/atlas",
  why: "The quest opens a pull request",
  changes: "Signs GitHub in for you",
  notice: "Files this command reads are not checked",
  limit: null,
};

export function CommandStates() {
  return (
    <GalleryGroup title="Command to run: waiting, running, failed, in a terminal, uncertain and declined">
      <div className="grid grid-cols-2 items-start gap-6 rounded-surface p-6 ring-1 ring-divider">
        <CommandCard {...BUILD} meta="2m" status={null} lines={[]} canSendOutput onRun={noop} onDecline={noop} />
        <CommandCard {...BUILD} meta="3m" status={{ text: "Running", tone: "working" }} lines={["> atlas@1.4.0 build", "vite v7 building for production", "transforming 412 modules"]} pager={{ position: 1, total: 3, onPositionChange: noop }} />
        <CommandCard {...BUILD} meta="9m" status={{ text: "Failed with exit 1", tone: "danger" }} lines={["src/app.tsx: Cannot find module './session'", "build failed in 4.1 s"]} onDone={noop} />
        <CommandCard {...SIGN_IN} meta="1m" status={{ text: "Running in a terminal", tone: "working" }} lines={[]} onTerminal={noop} />
        <CommandCard {...SIGN_IN} meta="1h" status={{ text: "Outcome unknown: the engine stopped while the command ran", tone: "waiting" }} lines={[]} onTerminal={noop} onDone={noop} />
        <CommandCard {...SIGN_IN} meta="2h" status={{ text: "Declined", tone: "muted" }} lines={[]} note="Use the deploy key instead" onDone={noop} />
      </div>
    </GalleryGroup>
  );
}
