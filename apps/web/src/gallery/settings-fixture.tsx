import { useState, type ReactNode } from "react";
import { SettingsPanel } from "../ui/settings/settings-panel";
import type { SettingsActions, SettingsData, SettingsFailures, SettingsView } from "../ui/settings/settings-types";
import { noop } from "./fixtures";
import { environmentFor, saved } from "./settings-data";
import { FIXTURE_NOW } from "./settings-fixtures";

type SettingsFixtureProps = { data: SettingsData; failures?: SettingsFailures; openAccountId?: string; hasVariables?: boolean; children?: ReactNode };

/** The whole Settings panel on fixture data, with the presses that only change what is shown wired up. */
export function SettingsFixture({ data, failures = {}, openAccountId, hasVariables = false, children }: SettingsFixtureProps) {
  const [view, setView] = useState<SettingsView>({ openAccountId: openAccountId ?? null, isRegistryOpen: false, scope: { kind: "all_projects" } });
  const [isAutoUpdate, setIsAutoUpdate] = useState(data.isAutoUpdate);
  const actions: SettingsActions = {
    onRetry: noop,
    onApplyUpdate: noop,
    onApplyAllUpdates: noop,
    onSetAutoUpdate: (isAutomatic) => setIsAutoUpdate({ status: "ready", data: isAutomatic }),
    onOpenAccount: (accountId) => setView((current) => ({ ...current, openAccountId: accountId })),
    onSignInAgent: noop,
    onSignInAccount: noop,
    onInstallAgent: noop,
    onToggleRegistry: () => setView((current) => ({ ...current, isRegistryOpen: !current.isRegistryOpen })),
    onChooseCeo: noop,
    onSaveKey: saved,
    onRemoveKey: noop,
    onScopeChange: (scope) => setView((current) => ({ ...current, scope })),
    onSaveVariable: saved,
    onRemoveVariable: noop,
    onSetStorageLimit: noop,
    onClearStorage: noop,
  };
  const environment: SettingsData["environment"] = hasVariables ? { status: "ready", data: environmentFor(view.scope) } : data.environment;
  return (
    <SettingsPanel data={{ ...data, isAutoUpdate, environment }} view={view} failures={failures} actions={actions} now={FIXTURE_NOW}>
      {children}
    </SettingsPanel>
  );
}
