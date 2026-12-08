import type { ReactNode } from "react";
import { SetupAgentsCard } from "../ui/cards/setup-agents-card";
import { ready } from "../ui/loadable";
import { SETUP_AGENTS, SETUP_AGENTS_EVERY_STATE } from "./card-fixtures";
import { noop } from "./fixtures";
import { GalleryGroup } from "./gallery-group";
import { SetupCeoFixture } from "./setup-ceo-fixture";
import { SetupProjectsFixture } from "./setup-projects-fixture";

function SetupState({ name, children }: { name: string; children: ReactNode }) {
  return (
    <div role="group" aria-label={`Setup: ${name}`} className="grid content-start">
      {children}
    </div>
  );
}

export function SetupStates() {
  return (
    <GalleryGroup title="Setup: each card in each state">
      <div className="wall-tile grid items-start gap-6 rounded-surface p-6 ring-1 ring-divider xl:grid-cols-2">
        <SetupState name="every agent state">
          <SetupAgentsCard agents={ready(SETUP_AGENTS_EVERY_STATE)} onAct={noop} onContinue={noop} />
        </SetupState>
        <SetupState name="a press failed">
          <SetupAgentsCard agents={ready(SETUP_AGENTS.slice(1, 3))} failure="The registry could not be reached" onAct={noop} onContinue={noop} />
        </SetupState>
        <SetupState name="agents loading">
          <SetupAgentsCard agents={{ status: "loading" }} onAct={noop} onContinue={noop} />
        </SetupState>
        <SetupState name="agents not served yet">
          <SetupAgentsCard agents={{ status: "unavailable" }} onAct={noop} onContinue={noop} />
        </SetupState>
        <SetupState name="no agents found">
          <SetupAgentsCard agents={ready([])} onAct={noop} onContinue={noop} />
        </SetupState>
        <SetupState name="no projects yet">
          <SetupProjectsFixture projects={[]} />
        </SetupState>
        <SetupState name="nothing chosen yet">
          <SetupProjectsFixture />
        </SetupState>
        <SetupState name="a folder not added">
          <SetupProjectsFixture failure="Type the folder's whole path" />
        </SetupState>
        <SetupState name="nothing chosen">
          <SetupCeoFixture initialId={null} />
        </SetupState>
        <SetupState name="no agent can run the CEO">
          <SetupCeoFixture choices={ready([])} initialId={null} />
        </SetupState>
        <SetupState name="start failed">
          <SetupCeoFixture failure="a CEO is already assigned to another project" />
        </SetupState>
        <SetupState name="set up, not started">
          <SetupCeoFixture isSetUp initialId={null} failure="the CEO's agent did not answer" />
        </SetupState>
      </div>
    </GalleryGroup>
  );
}
