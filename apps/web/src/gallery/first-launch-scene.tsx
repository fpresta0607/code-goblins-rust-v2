import { Goblin } from "../ui/goblin";
import { ready } from "../ui/loadable";
import { PixelHeading } from "../ui/pixel-heading";
import { SetupAgentsCard } from "../ui/cards/setup-agents-card";
import { Wall } from "../ui/wall";
import { AppWindow } from "./app-window";
import { SETUP_AGENTS } from "./card-fixtures";
import { FirstLaunchSidebar } from "./first-launch-sidebar";
import { noop } from "./fixtures";

export function FirstLaunchScene() {
  return (
    <AppWindow title="First launch">
      <FirstLaunchSidebar />
      <div className="relative isolate grid min-w-0 place-content-center justify-items-center gap-6 p-8">
        <Wall scene="regular" isVeiled={false} />
        <div className="grid justify-items-center gap-2">
          <Goblin persona="ceo" state="idle" size="hero" isLive />
          <PixelHeading as="h1" size="hero" className="text-center">
            Welcome to the workshop
          </PixelHeading>
        </div>
        <SetupAgentsCard agents={ready(SETUP_AGENTS)} onAct={noop} onContinue={noop} />
      </div>
    </AppWindow>
  );
}
