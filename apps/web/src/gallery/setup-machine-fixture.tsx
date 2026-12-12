import { setupMachine, type MachineView } from "../shell/first-run-cards";
import type { SetupDependency, SetupReport } from "../setup-api";
import { SetupMachineCard } from "../ui/cards/setup-machine-card";
import { ready, type Loadable } from "../ui/loadable";
import { noop } from "./fixtures";

const program = (id: string, name: string, version: string | null, changes: Partial<SetupDependency> = {}): SetupDependency => ({
  id,
  name,
  found: true,
  version,
  detail: null,
  is_current: null,
  installed: null,
  ...changes,
});

const MISSING = { found: false, version: null };
const NO_PINNED_BROWSER = "GOBLINS_CHROMIUM is not set; this build carries no pinned browser with a published checksum, so Goblins cannot install one";

export const MACHINE_REPORT: SetupReport = {
  dependencies: [
    program("git", "Git", "2.43.0"),
    program("node", "Node.js", "22.3.0"),
    program("bubblewrap", "Bubblewrap", null, MISSING),
    program("pasta", "pasta", null, MISSING),
    program("herdr_core", "Herdr Core", "0.1.23", { is_current: true }),
    program("browser", "Browser", null, { ...MISSING, detail: NO_PINNED_BROWSER }),
  ],
  preparation: [{ id: "install", title: "Install Bubblewrap and pasta", prepares: ["bubblewrap", "pasta"], needs_administrator: true, by_hand: null }],
};

export const MACHINE_HERDR_OUT_OF_DATE: SetupReport = {
  dependencies: [program("git", "Git", "2.43.0"), program("herdr_core", "Herdr Core", "0.1.20", { is_current: false })],
  preparation: [{ id: "parts", title: "Update Herdr Core", prepares: ["herdr_core"], needs_administrator: false, by_hand: null }],
};

export const MACHINE_HERDR_INSTALLED: SetupReport = {
  dependencies: [program("git", "Git", "2.43.0"), program("herdr_core", "Herdr Core", "0.1.20", { is_current: false, installed: "0.1.23" })],
  preparation: [
    {
      id: "open_again",
      title: "Open Code Goblins again",
      prepares: ["herdr_core"],
      needs_administrator: false,
      by_hand: "Herdr Core is installed in Goblins's own folder; close Code Goblins and open it again to use it",
    },
  ],
};

export const MACHINE_HERDR_UNPINNED: SetupReport = {
  dependencies: [program("git", "Git", "2.43.0"), program("herdr_core", "Herdr Core", "0.1.20", { is_current: false })],
  preparation: [
    {
      id: "herdr_core",
      title: "Update Herdr Core",
      prepares: ["herdr_core"],
      needs_administrator: false,
      by_hand: "Goblins has no pinned Herdr Core with a published checksum for this system: update Code Goblins, then open it again",
    },
  ],
};

export const MACHINE_HERDR_SILENT: SetupReport = {
  dependencies: [program("git", "Git", "2.43.0"), program("pasta", "pasta", null, MISSING), program("herdr_core", "Herdr Core", null)],
  preparation: [{ id: "install", title: "Install pasta", prepares: ["pasta"], needs_administrator: true, by_hand: null }],
};

export const MACHINE_READY: SetupReport = { dependencies: [program("git", "Git", "2.43.0"), program("herdr_core", "Herdr Core", "0.1.23", { is_current: true })], preparation: [] };

type SetupMachineFixtureProps = { machine?: Loadable<MachineView>; isInstalling?: boolean; failure?: string; progress?: string };

export function SetupMachineFixture({ machine = ready(setupMachine(MACHINE_REPORT)), isInstalling = false, failure, progress }: SetupMachineFixtureProps) {
  return (
    <SetupMachineCard
      machine={machine}
      isInstalling={isInstalling}
      isBusy={isInstalling}
      failure={failure}
      progress={progress}
      onInstall={noop}
      onInstallParts={noop}
      onRetry={noop}
      onContinue={noop}
    />
  );
}
