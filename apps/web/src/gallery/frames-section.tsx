import { AlertToast } from "../ui/alert-toast";
import { CommandCenterButton } from "../ui/command-center-button";
import { DialogueFrame } from "../ui/dialogue-frame";
import { Goblin } from "../ui/goblin";
import { Keycap } from "../ui/keycap";
import { NavRow } from "../ui/nav-row";
import { TextButton } from "../ui/text-button";
import { Wordmark } from "../ui/wordmark";
import { CrewFixtureRow } from "./crew-fixture-row";
import { CEO_CREW, CREW, noop } from "./fixtures";
import { GalleryGroup } from "./gallery-group";
import { GallerySection } from "./gallery-section";

const EVERY_STATE_ROWS = [
  { id: "idle", persona: "general", state: "idle", title: "Idle quest", detail: "no repository" },
  { id: "thinking", persona: "planner", state: "thinking", title: "Thinking quest", detail: "no repository" },
  { id: "working", persona: "builder", state: "working", title: "Working quest", detail: "no repository" },
  { id: "waiting", persona: "reviewer", state: "waiting", title: "Waiting quest", detail: "no repository" },
  { id: "done", persona: "tester", state: "done", title: "Done quest", detail: "no repository" },
  { id: "failed", persona: "debugger", state: "failed", title: "Failed quest", detail: "no repository" },
  { id: "afk", persona: "operations", state: "afk", title: "Away quest", detail: "no repository" },
  { id: "demon", persona: "security", state: "demon", title: "Demon quest", detail: "no repository" },
] as const;

export function FramesSection() {
  return (
    <GallerySection id="frames" title="Frames and rows">
      <GalleryGroup title="Dialogue frame">
        <div className="grid gap-4">
          <div className="max-w-composer">
            <DialogueFrame>
              <div className="flex items-center gap-2">
                <Goblin persona="ceo" state="idle" size="sm" />
                <span className="font-semibold">The CEO asks</span>
              </div>
              <p className="text-md">Fix the checkout race now, or quarantine the test and ship?</p>
              <div className="flex items-center gap-1">
                <TextButton onClick={noop}>Skip</TextButton>
                <span className="flex-1" />
                <Keycap icon="send" onClick={noop}>
                  Send decision
                </Keycap>
              </div>
            </DialogueFrame>
          </div>
          <div className="w-fit">
            <AlertToast persona="reviewer" state="waiting" title="Checkout review" detail="Moss needs your call" onOpen={noop} onDismiss={noop} />
          </div>
        </div>
      </GalleryGroup>

      <GalleryGroup title="Sidebar rows">
        <div className="flex flex-wrap items-start gap-8">
          <div className="grid w-sidebar gap-1 rounded-surface bg-sunk p-3">
            <Wordmark />
            <NavRow icon="plus" label="New quest" onClick={noop} />
            <NavRow icon="search" label="Search" hint="Ctrl K" onClick={noop} />
            <CommandCenterButton count={0} onClick={noop} />
            <CommandCenterButton count={3} onClick={noop} />
            <NavRow icon="moon" label="Away" aria-pressed={false} onClick={noop} />
            <NavRow icon="moon" label="Away" tone="waiting" aria-pressed onClick={noop} />
            <NavRow icon="moon" label="Saving report" disabled />
            <NavRow icon="warning" label="Reset Away" tone="danger" onClick={noop} />
          </div>
          <div className="grid w-sidebar-collapsed justify-items-center gap-1 rounded-surface bg-sunk px-1 py-3">
            <Wordmark isCollapsed />
            <NavRow icon="plus" label="New quest" isCollapsed onClick={noop} />
            <CommandCenterButton count={0} isCollapsed onClick={noop} />
            <CommandCenterButton count={3} isCollapsed onClick={noop} />
            <NavRow icon="moon" label="Away" tone="waiting" isCollapsed aria-pressed onClick={noop} />
            <NavRow icon="warning" label="Reset Away" tone="danger" isCollapsed onClick={noop} />
          </div>
          <div className="grid w-sidebar gap-1 rounded-surface bg-sunk p-3">
            <CrewFixtureRow crew={CEO_CREW} isOpen />
            {CREW.map((crew) => (
              <CrewFixtureRow key={crew.id} crew={crew} />
            ))}
          </div>
          <div className="grid w-sidebar-collapsed justify-items-center gap-1 rounded-surface bg-sunk px-1 py-3">
            {CREW.map((crew) => (
              <CrewFixtureRow key={crew.id} crew={crew} isCollapsed />
            ))}
          </div>
        </div>
      </GalleryGroup>

      <GalleryGroup title="Every state">
        <div className="grid w-sidebar gap-1 rounded-surface bg-sunk p-3">
          {EVERY_STATE_ROWS.map((crew) => (
            <CrewFixtureRow key={crew.id} crew={crew} />
          ))}
        </div>
      </GalleryGroup>
    </GallerySection>
  );
}
