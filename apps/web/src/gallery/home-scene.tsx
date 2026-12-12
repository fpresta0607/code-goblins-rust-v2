import { useState } from "react";
import { Tour } from "../shell/tour";
import { nextTourState, type TourState } from "../shell/tour-model";
import { TextButton } from "../ui/text-button";
import { UserMessage } from "../ui/stream/user-message";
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
  const [tour, setTour] = useState<TourState>({ kind: "unoffered" });
  const [message, setMessage] = useState("");
  const isWaiting = waitingCount > 0;
  return (
    <div data-tour-root="" className="grid gap-2">
      {!isWaiting && <div><TextButton onClick={() => setTour(nextTourState(tour, "start"))}>Start tour</TextButton></div>}
      <AppWindow title={isWaiting ? "Home" : "Home, nothing waiting"}>
        <CrewSidebar openIds={["ceo"]} commandCenterCount={waitingCount} />
        <div className="relative isolate grid min-w-0 place-content-center justify-items-center gap-6 p-8">
          <Wall scene={message ? "working" : "regular"} isVeiled={!!message} />
          <div className="absolute top-4 right-4 flex items-center gap-4">
            {isWaiting && (
              <AlertToast persona="reviewer" state="waiting" title="Checkout review" detail="Moss needs your call" onOpen={noop} onDismiss={noop} />
            )}
            <IconButton icon="plus" label="New tile" onClick={noop} />
          </div>
          {message ? <UserMessage>{message}</UserMessage> : <div className="grid justify-items-center gap-2">
            <Goblin persona="ceo" state="idle" size="hero" isLive />
            <PixelHeading as="h1" size="hero" className="text-center">
              What are we building?
            </PixelHeading>
          </div>}
          <div data-feature="composer" className="w-composer max-w-full">
            <ComposerFixture variant={message ? "home" : "hero"} initialMode="ask" placeholder="Tell the CEO what to build" onSend={setMessage} />
          </div>
        </div>
      </AppWindow>
      {tour.kind === "card" && <Tour idea={tour.idea} mode="ask" onMove={(event) => setTour(nextTourState(tour, event))} onPress={() => setTour({ kind: "left" })} />}
    </div>
  );
}
