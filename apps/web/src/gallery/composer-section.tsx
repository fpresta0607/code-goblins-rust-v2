import { useState } from "react";
import { Composer } from "../ui/composer";
import { SlashMenu } from "../ui/slash-menu";
import { ComposerFixture } from "./composer-fixture";
import { SLASH_ITEMS } from "./card-fixtures";
import { noop } from "./fixtures";
import { GalleryGroup } from "./gallery-group";
import { GallerySection } from "./gallery-section";

export function ComposerSection() {
  const [activeId, setActiveId] = useState(SLASH_ITEMS[0]?.id ?? "");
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
      <GalleryGroup title="Typing a slash lists skills and commands">
        <div className="grid max-w-composer gap-2">
          <SlashMenu items={SLASH_ITEMS} activeId={activeId} onPick={setActiveId} />
          <ComposerFixture variant="dock" initialMode="ask" placeholder="Tell the CEO" initialDraft="/" />
        </div>
      </GalleryGroup>
    </GallerySection>
  );
}
