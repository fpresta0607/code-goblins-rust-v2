import { Composer } from "../ui/composer";
import { ComposerFixture } from "./composer-fixture";
import { SLASH_COMMANDS } from "./card-fixtures";
import { noop } from "./fixtures";
import { GalleryGroup } from "./gallery-group";
import { GallerySection } from "./gallery-section";

export function ComposerSection() {
  return (
    <GallerySection id="composer" title="Composer">
      <GalleryGroup title="Two modes. Shift Tab switches, and the outline shows which is on">
        <div className="flex flex-wrap gap-6">
          <ComposerFixture variant="hero" initialMode="ask" placeholder="Tell the CEO what to build" />
          <ComposerFixture variant="hero" initialMode="away" placeholder="Tell the CEO what to build" />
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
          <Composer variant="dock" mode="ask" draft="" placeholder="Tell the CEO" canSend={false} onDraftChange={noop} onModeChange={noop} onSend={noop} />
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
    </GallerySection>
  );
}
