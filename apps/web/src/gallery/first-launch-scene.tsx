import { Goblin } from "../ui/goblin";
import { PixelHeading } from "../ui/pixel-heading";
import { Wall } from "../ui/wall";
import { AppWindow } from "./app-window";
import { FirstLaunchSidebar } from "./first-launch-sidebar";
import { SetupAgentsFixture } from "./setup-agents-fixture";

export function FirstLaunchScene() {
  return (
    <AppWindow title="First launch">
      <FirstLaunchSidebar />
      <div className="relative isolate grid min-w-0 grid-cols-1 place-content-center justify-items-center gap-6 p-3 lg:p-8">
        <Wall scene="regular" isVeiled={false} />
        <div className="grid justify-items-center gap-2">
          <Goblin persona="ceo" state="idle" size="hero" isLive />
          <PixelHeading as="h1" size="hero" className="text-center">
            Welcome to the workshop
          </PixelHeading>
        </div>
        <SetupAgentsFixture />
      </div>
    </AppWindow>
  );
}
