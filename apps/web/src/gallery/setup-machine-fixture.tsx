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
  ...changes,
});

const MISSING = { found: false, version: null };

export const MACHINE_REPORT: SetupReport = {
  dependencies: [
    program("git", "Git", "2.43.0"),
    program("node", "Node.js", "22.3.0"),
    program("bubblewrap", "Bubblewrap", null, MISSING),
    program("pasta", "pasta", null, MISSING),
    program("herdr_core", "Herdr Core", "0.1.23", { is_current: true }),
    program("browser", "Browser", null, MISSING),
  ],
  preparation: [{ id: "install", title: "Install Bubblewrap and pasta", prepares: ["bubblewrap", "pasta"], needs_administrator: true, by_hand: null }],
};

export const MACHINE_HERDR_OUT_OF_DATE: SetupReport = {
  dependencies: [program("git", "Git", "2.43.0"), program("herdr_core", "Herdr Core", "0.1.20", { is_current: false })],
  preparation: [{ id: "herdr_core", title: "Update Herdr Core", prepares: ["herdr_core"], needs_administrator: false, by_hand: "Code Goblins carries the Herdr Core it needs: update Code Goblins, then open it again" }],
};

export const MACHINE_HERDR_SILENT: SetupReport = {
  dependencies: [program("git", "Git", "2.43.0"), program("pasta", "pasta", null, MISSING), program("herdr_core", "Herdr Core", null)],
  preparation: [{ id: "install", title: "Install pasta", prepares: ["pasta"], needs_administrator: true, by_hand: null }],
};

export const MACHINE_READY: SetupReport = { dependencies: [program("git", "Git", "2.43.0"), program("herdr_core", "Herdr Core", "0.1.23", { is_current: true })], preparation: [] };

type SetupMachineFixtureProps = { machine?: Loadable<MachineView>; isInstalling?: boolean; failure?: string };

export function SetupMachineFixture({ machine = ready(setupMachine(MACHINE_REPORT)), isInstalling = false, failure }: SetupMachineFixtureProps) {
  return <SetupMachineCard machine={machine} isInstalling={isInstalling} isBusy={isInstalling} failure={failure} onInstall={noop} onRetry={noop} onContinue={noop} />;
}
