import { Icon } from "../Icon";
import { CommandCenterPanel } from "../ui/cards/command-center-panel";
import { Tile } from "../ui/tile";
import { Wall } from "../ui/wall";
import { StreamNote } from "../shell/stream-note";
import { AppWindow } from "./app-window";
import { CrewSidebar } from "./crew-sidebar";
import { noop } from "./fixtures";
import { QuestionCardFixture } from "./question-card-fixture";
import { WorkChat } from "./work-chat";

export function CommandCenterScene() {
  return (
    <AppWindow title="Command Center">
      <CrewSidebar openIds={["ceo"]} commandCenterCount={1} ceo={{ id: "ceo", persona: "ceo", state: "waiting", title: "CEO", detail: "all projects" }} />
      <div className="relative isolate grid min-h-0 min-w-0 grid-cols-1 lg:grid-work">
        <Wall scene="working" isVeiled />
        <WorkChat
          prompt="Fix the failing login tests on atlas, then open a pull request."
          reply="On it. Pip has the fix and Moss will check the patch before anything merges."
        >
          <StreamNote icon="inbox" text="1 card waits in the Command Center" />
        </WorkChat>
        <div className="grid min-h-0 min-w-0 border-divider lg:border-l">
          <Tile lead={<Icon name="inbox" />} name="Command Center" onNewTile={noop} onClose={noop}>
            <CommandCenterPanel>
              <QuestionCardFixture />
            </CommandCenterPanel>
          </Tile>
        </div>
      </div>
    </AppWindow>
  );
}
