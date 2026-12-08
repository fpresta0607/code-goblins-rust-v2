import { useState } from "react";
import { Composer } from "../ui/composer";
import { noop } from "./fixtures";
import { GalleryGroup } from "./gallery-group";
import { GallerySection } from "./gallery-section";

export function ComposerSection() {
  const [heroDraft, setHeroDraft] = useState("");
  const [dockDraft, setDockDraft] = useState("Merge it.");
  return (
    <GallerySection id="composer" title="Composer">
      <GalleryGroup title="Hero">
        <Composer
          variant="hero"
          draft={heroDraft}
          placeholder="Tell the CEO what to build"
          harness="claude"
          project={{ value: "All projects", onPick: noop }}
          model={{ value: "Opus 5.5", effort: "high", onPick: noop }}
          permissions={{ value: "Ask first", onPick: noop }}
          onDraftChange={setHeroDraft}
          onAttach={noop}
          onDictate={noop}
          onSend={noop}
        />
      </GalleryGroup>
      <GalleryGroup title="Dock">
        <div className="max-w-composer">
          <Composer
            variant="dock"
            draft={dockDraft}
            placeholder="Tell the CEO"
            harness="codex"
            model={{ value: "Codex", effort: "medium", onPick: noop }}
            onDraftChange={setDockDraft}
            onAttach={noop}
            onDictate={noop}
            onSend={noop}
          />
        </div>
      </GalleryGroup>
    </GallerySection>
  );
}
