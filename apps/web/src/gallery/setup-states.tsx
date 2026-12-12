import type { ReactNode } from "react";
import { setupMachine } from "../shell/first-run-cards";
import { ready } from "../ui/loadable";
import { SETUP_AGENTS_EVERY_STATE } from "./card-fixtures";
import { GalleryGroup } from "./gallery-group";
import { SetupAgentsFixture } from "./setup-agents-fixture";
import { SetupCeoFixture } from "./setup-ceo-fixture";
import {
  MACHINE_BROWSER_MISMATCH,
  MACHINE_HERDR_INSTALLED,
  MACHINE_HERDR_OUT_OF_DATE,
  MACHINE_HERDR_SILENT,
  MACHINE_HERDR_UNPINNED,
  MACHINE_PARTS_MISSING,
  MACHINE_READY,
  SetupMachineFixture,
} from "./setup-machine-fixture";
import { SetupProjectsFixture } from "./setup-projects-fixture";

function SetupState({ name, children }: { name: string; children: ReactNode }) {
  return (
    <div role="group" aria-label={`Setup: ${name}`} className="grid grid-cols-1 content-start">
      {children}
    </div>
  );
}

export function SetupStates() {
  return (
    <GalleryGroup title="Setup: each card in each state">
      <div className="grid grid-cols-1 items-start gap-6 rounded-surface p-2 ring-1 ring-divider sm:p-6 xl:grid-cols-2">
        <SetupState name="computer missing programs">
          <SetupMachineFixture />
        </SetupState>
        <SetupState name="computer installing">
          <SetupMachineFixture isInstalling />
        </SetupState>
        <SetupState name="computer install refused">
          <SetupMachineFixture failure="Not installed: the administrator password was not given, so nothing was installed" />
        </SetupState>
        <SetupState name="herdr core and browser missing">
          <SetupMachineFixture machine={ready(setupMachine(MACHINE_PARTS_MISSING))} />
        </SetupState>
        <SetupState name="browser digest mismatch">
          <SetupMachineFixture machine={ready(setupMachine(MACHINE_BROWSER_MISMATCH))} />
        </SetupState>
        <SetupState name="herdr core out of date">
          <SetupMachineFixture machine={ready(setupMachine(MACHINE_HERDR_OUT_OF_DATE))} />
        </SetupState>
        <SetupState name="herdr core downloading">
          <SetupMachineFixture machine={ready(setupMachine(MACHINE_HERDR_OUT_OF_DATE))} isInstalling progress="Downloading, checking its SHA-256 and installing" />
        </SetupState>
        <SetupState name="herdr core download refused">
          <SetupMachineFixture
            machine={ready(setupMachine(MACHINE_HERDR_OUT_OF_DATE))}
            failure="Not installed: Herdr Core was not installed: the download does not match its pinned SHA-256"
          />
        </SetupState>
        <SetupState name="herdr core installed, open again">
          <SetupMachineFixture machine={ready(setupMachine(MACHINE_HERDR_INSTALLED))} />
        </SetupState>
        <SetupState name="herdr core without a pinned download">
          <SetupMachineFixture machine={ready(setupMachine(MACHINE_HERDR_UNPINNED))} />
        </SetupState>
        <SetupState name="herdr core not answering">
          <SetupMachineFixture machine={ready(setupMachine(MACHINE_HERDR_SILENT))} />
        </SetupState>
        <SetupState name="computer ready">
          <SetupMachineFixture machine={ready(setupMachine(MACHINE_READY))} />
        </SetupState>
        <SetupState name="computer loading">
          <SetupMachineFixture machine={{ status: "loading" }} />
        </SetupState>
        <SetupState name="every agent state">
          <SetupAgentsFixture agents={ready(SETUP_AGENTS_EVERY_STATE)} />
        </SetupState>
        <SetupState name="more agents">
          <SetupAgentsFixture initialMoreOpen />
        </SetupState>
        <SetupState name="a press failed">
          <SetupAgentsFixture failure="Could not install Codex" />
        </SetupState>
        <SetupState name="agents loading">
          <SetupAgentsFixture agents={{ status: "loading" }} />
        </SetupState>
        <SetupState name="agents not served yet">
          <SetupAgentsFixture agents={{ status: "unavailable" }} />
        </SetupState>
        <SetupState name="no agents found">
          <SetupAgentsFixture agents={ready({ shown: [], more: [] })} />
        </SetupState>
        <SetupState name="folder found">
          <SetupProjectsFixture kind="found" />
        </SetupState>
        <SetupState name="no folder">
          <SetupProjectsFixture kind="none" />
        </SetupState>
        <SetupState name="folder browser">
          <SetupProjectsFixture kind="browse" />
        </SetupState>
        <SetupState name="repositories">
          <SetupProjectsFixture kind="repositories" />
        </SetupState>
        <SetupState name="empty folder">
          <SetupProjectsFixture kind="empty" />
        </SetupState>
        <SetupState name="a folder not added">
          <SetupProjectsFixture kind="repositories" failure="Could not add atlas" />
        </SetupState>
        <SetupState name="nothing chosen yet">
          <SetupProjectsFixture />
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
