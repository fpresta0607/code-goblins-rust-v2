import { useState } from "react";
import { AlertToast } from "../ui/alert-toast";
import { Composer } from "../ui/composer";
import { Goblin } from "../ui/goblin";
import { IconButton } from "../ui/icon-button";
import { Keycap } from "../ui/keycap";
import { PixelHeading } from "../ui/pixel-heading";
import { AppWindow } from "./app-window";
import { CrewSidebar } from "./crew-sidebar";
import { noop } from "./fixtures";

export function HomeScene() {
  const [draft, setDraft] = useState("");
  return (
    <AppWindow title="Home">
      <CrewSidebar openIds={["ceo"]} commandCenterCount={1} />
      <div className="wall-home relative grid min-w-0 place-content-center justify-items-center gap-6 p-8">
        <div className="absolute top-4 right-4 flex items-center gap-4">
          <AlertToast persona="reviewer" state="waiting" title="Checkout review" detail="Moss needs your call" onOpen={noop} onDismiss={noop} />
          <IconButton icon="plus" label="New tile" onClick={noop} />
        </div>
        <div className="grid justify-items-center gap-2">
          <Goblin persona="ceo" state="idle" size="hero" isLive />
          <PixelHeading as="h1" size="hero" className="text-center">
            What are we building?
          </PixelHeading>
        </div>
        <Composer
          variant="hero"
          draft={draft}
          placeholder="Tell the CEO what to build"
          harness="claude"
          project={{ value: "All projects", onPick: noop }}
          model={{ value: "Opus 5.5", effort: "high", onPick: noop }}
          permissions={{ value: "Ask first", onPick: noop }}
          onDraftChange={setDraft}
          onAttach={noop}
          onDictate={noop}
          onSend={noop}
        />
        <Keycap isLarge icon="inbox" count={1} aria-label="Command Center, 1 waiting" onClick={noop}>
          Command Center
        </Keycap>
      </div>
    </AppWindow>
  );
}
