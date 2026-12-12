import { Icon } from "../Icon";
import { FoldLine } from "../ui/stream/fold-line";
import { Tile } from "../ui/tile";
import { Wall } from "../ui/wall";
import { AppWindow } from "./app-window";
import { CrewSidebar } from "./crew-sidebar";
import { noop } from "./fixtures";
import { LauncherFixture } from "./launcher-fixture";
import { WorkChat } from "./work-chat";

export function LauncherScene() {
  return (
    <AppWindow title="New tile">
      <CrewSidebar openIds={["ceo"]} commandCenterCount={1} />
      <div className="relative isolate grid min-h-0 min-w-0 grid-cols-1 lg:grid-work">
        <Wall scene="working" isVeiled />
        <WorkChat
          prompt="Fix the failing login tests on atlas, then open a pull request."
          reply="On it. Pip has the fix and Moss will check the patch before anything merges."
        >
          <FoldLine hasMark label="3 actions" onClick={noop} />
        </WorkChat>
        <div className="grid min-h-0 min-w-0 border-divider lg:border-l">
          <Tile lead={<Icon name="plus" />} name="New tile" onClose={noop}>
            <LauncherFixture />
          </Tile>
        </div>
      </div>
    </AppWindow>
  );
}
