import { AlertToast } from "../ui/alert-toast";
import { Goblin } from "../ui/goblin";
import { IconButton } from "../ui/icon-button";
import { PixelHeading } from "../ui/pixel-heading";
import { Wall } from "../ui/wall";
import { AppWindow } from "./app-window";
import { ComposerFixture } from "./composer-fixture";
import { CrewSidebar } from "./crew-sidebar";
import { noop } from "./fixtures";

export function HomeScene({ waitingCount }: { waitingCount: number }) {
  const isWaiting = waitingCount > 0;
  return (
    <AppWindow title={isWaiting ? "Home" : "Home, nothing waiting"}>
      <CrewSidebar openIds={["ceo"]} commandCenterCount={waitingCount} />
      <div className="relative isolate grid min-w-0 grid-cols-1 place-content-center justify-items-center gap-6 p-3 lg:p-8">
        <Wall scene="regular" isVeiled={false} />
        <div className="absolute inset-x-3 top-4 flex items-center justify-end gap-4 lg:inset-x-4">
          {isWaiting && (
            <AlertToast persona="reviewer" state="waiting" title="Checkout review" detail="Moss needs your call" onOpen={noop} onDismiss={noop} />
          )}
          <IconButton icon="plus" label="New tile" onClick={noop} />
        </div>
        <div className="grid justify-items-center gap-2">
          <Goblin persona="ceo" state="idle" size="hero" isLive />
          <PixelHeading as="h1" size="hero" className="text-center">
            What are we building?
          </PixelHeading>
        </div>
        <ComposerFixture variant="hero" initialMode="ask" placeholder="Tell the CEO what to build" />
      </div>
    </AppWindow>
  );
}
