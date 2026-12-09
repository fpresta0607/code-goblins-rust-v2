import { Composer } from "../ui/composer";
import type { ComposerMode } from "../ui/composer-mode";
import type { MentionGoblin } from "../ui/goblin-mentions";
import { ready, type Loadable } from "../ui/loadable";
import { ComposerFixture } from "./composer-fixture";
import { SLASH_COMMANDS } from "./card-fixtures";
import { noop } from "./fixtures";
import { GalleryGroup } from "./gallery-group";
import { GallerySection } from "./gallery-section";

const UNSWITCHED_MODES: readonly ComposerMode[] = ["checking", "saving", "unreadable", "unknown"];

const PROJECT_FILES: readonly string[] = ["README.md", "Cargo.toml", "src/main.rs", "src/auth/session.rs", "docs/release-checklist.md"];
const GOBLINS_IN_PLAY: readonly MentionGoblin[] = [
  { chatId: "pip-chat", name: "Pip", quest: "Login tests", persona: "builder" },
  { chatId: "moss-chat", name: "Moss", quest: "Review the login fix", persona: "reviewer" },
];

const FILE_LIST_STATES: readonly { draft: string; files: Loadable<readonly string[]> }[] = [
  { draft: "@", files: { status: "loading" } },
  { draft: "@zzz", files: ready(PROJECT_FILES) },
  { draft: "@", files: { status: "unavailable" } },
  { draft: "@", files: { status: "error", message: "The controller did not answer" } },
];

export function ComposerSection() {
  return (
    <GallerySection id="composer" title="Composer">
      <GalleryGroup title="Two modes. Shift Tab switches, and the outline shows which is on">
        <div className="flex flex-wrap gap-6">
          <ComposerFixture variant="hero" initialMode="ask" placeholder="Tell the CEO what to build" />
          <ComposerFixture variant="hero" initialMode="away" placeholder="Tell the CEO what to build" />
        </div>
      </GalleryGroup>
      <GalleryGroup title="Before the switch is read, while Away saves its report, when the switch cannot be read, and when the read failed">
        <div className="flex flex-wrap gap-6">
          {UNSWITCHED_MODES.map((mode) => (
            <ComposerFixture key={mode} variant="hero" initialMode={mode} placeholder="Tell the CEO what to build" />
          ))}
        </div>
        <div className="grid max-w-composer gap-4">
          {UNSWITCHED_MODES.map((mode) => (
            <ComposerFixture key={mode} variant="dock" initialMode={mode} placeholder="Tell the CEO" />
          ))}
        </div>
      </GalleryGroup>
      <GalleryGroup title="Dock">
        <div className="grid max-w-composer gap-4">
          <ComposerFixture variant="dock" initialMode="ask" placeholder="Tell the CEO" initialDraft="Merge it." />
          <ComposerFixture variant="dock" initialMode="away" placeholder="Tell the CEO" />
        </div>
      </GalleryGroup>
      <GalleryGroup title="Nothing to send, and attach and dictate unavailable">
        <div className="grid max-w-composer gap-4">
          <Composer variant="dock" mode="ask" draft="" placeholder="Tell the CEO" canSend={false} onDraftChange={noop} onSend={noop} />
        </div>
      </GalleryGroup>
      <GalleryGroup title="A draft that opens with an exclamation mark is a command, and the key runs it in a terminal">
        <div className="flex flex-wrap gap-6">
          <ComposerFixture variant="hero" initialMode="ask" placeholder="Tell the CEO what to build" initialDraft="!cargo test login" />
        </div>
        <div className="grid max-w-composer gap-4">
          <ComposerFixture variant="dock" initialMode="ask" placeholder="Tell the CEO" initialDraft="!cargo test login" isTurnRunning canSendNow />
          <ComposerFixture variant="dock" initialMode="ask" placeholder="Tell the CEO" initialDraft="!" />
        </div>
      </GalleryGroup>
      <GalleryGroup title="Typing a slash lists the skills and commands the agent reported">
        <div className="grid max-w-composer gap-4 pt-slash-menu">
          <ComposerFixture variant="dock" initialMode="ask" placeholder="Tell the CEO" initialDraft="/" commands={SLASH_COMMANDS} />
        </div>
      </GalleryGroup>
      <GalleryGroup title="A slash with nothing reported lists nothing">
        <div className="grid max-w-composer gap-4">
          <ComposerFixture variant="dock" initialMode="ask" placeholder="Tell the CEO" initialDraft="/" commands={[]} />
        </div>
      </GalleryGroup>
      <GalleryGroup title="Typing an at sign lists the project's files, filtered as you type">
        <div className="grid max-w-composer gap-4 pt-slash-menu">
          <ComposerFixture variant="dock" initialMode="ask" placeholder="Tell the CEO" initialDraft="Look at @" files={ready(PROJECT_FILES)} />
        </div>
      </GalleryGroup>
      <GalleryGroup title="The goblins in play come first, by name with their quest and portrait, then the files">
        <div className="grid max-w-composer gap-4 pt-slash-menu">
          <ComposerFixture variant="dock" initialMode="ask" placeholder="Tell the CEO" initialDraft="Ask @" files={ready(PROJECT_FILES)} goblins={GOBLINS_IN_PLAY} />
        </div>
      </GalleryGroup>
      <GalleryGroup title="The file list while it loads, when nothing matches, when the engine does not serve it, and when the read failed">
        <div className="grid max-w-composer gap-4">
          {FILE_LIST_STATES.map(({ draft, files }) => (
            <div key={files.status + draft} className="pt-slash-menu">
              <ComposerFixture variant="dock" initialMode="ask" placeholder="Tell the CEO" initialDraft={draft} files={files} />
            </div>
          ))}
        </div>
      </GalleryGroup>
      <GalleryGroup title="While a turn runs: Stop with nothing typed, Send to queue, and Send now where the engine takes the message into the turn">
        <div className="grid max-w-composer gap-4">
          <ComposerFixture variant="dock" initialMode="ask" placeholder="Message Pip" isTurnRunning />
          <ComposerFixture variant="dock" initialMode="ask" placeholder="Message Pip" initialDraft="Also cover the expired case" isTurnRunning />
          <ComposerFixture variant="dock" initialMode="ask" placeholder="Message Pip" initialDraft="Also cover the expired case" isTurnRunning canSendNow />
        </div>
      </GalleryGroup>
    </GallerySection>
  );
}
