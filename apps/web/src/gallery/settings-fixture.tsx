import { useState } from "react";
import type { SettingsSlots } from "../ui/settings/settings-section-body";
import { SettingsPanel } from "../ui/settings/settings-panel";
import type { SettingsSectionId } from "../ui/settings-sections";
import type { SettingsActions, SettingsData, SettingsFailures, SettingsView } from "../ui/settings/settings-types";
import { noop } from "./fixtures";
import { environmentFor, saved } from "./settings-data";
import { FIXTURE_NOW } from "./settings-fixtures";

type SettingsFixtureProps = {
  data: SettingsData;
  initialSection?: SettingsSectionId | null;
  failures?: SettingsFailures;
  openAccountId?: string;
  hasVariables?: boolean;
  slots?: SettingsSlots;
};

/** The whole Settings panel on fixture data, with the presses that only change what is shown wired up. */
export function SettingsFixture({ data, initialSection = null, failures = {}, openAccountId, hasVariables = false, slots }: SettingsFixtureProps) {
  const [section, setSection] = useState(initialSection);
  const [view, setView] = useState<SettingsView>({ openAccountId: openAccountId ?? null, isMoreAgentsOpen: false, scope: { kind: "all_projects" }, openArchived: null, isRemovingData: false });
  const [isAutoUpdate, setIsAutoUpdate] = useState(data.isAutoUpdate);
  const [models, setModels] = useState(data.models);
  const actions: SettingsActions = {
    onRetry: noop,
    onApplyUpdate: noop,
    onApplyAllUpdates: noop,
    onSetAutoUpdate: (isAutomatic) => setIsAutoUpdate({ status: "ready", data: isAutomatic }),
    onOpenAccount: (accountId) => setView((current) => ({ ...current, openAccountId: accountId })),
    onSignInAgent: noop,
    onInstallAgent: noop,
    onToggleMoreAgents: () => setView((current) => ({ ...current, isMoreAgentsOpen: !current.isMoreAgentsOpen })),
    onSetAgentDefaults: (_agentId, picked) =>
      setModels((current) =>
        current.status === "ready"
          ? { status: "ready", data: { ...current.data, defaults: { ...(picked.model ? { model: picked.model } : {}), ...(picked.effort ? { effort: picked.effort } : {}) } } }
          : current,
      ),
    onChooseCeo: noop,
    onSaveKey: saved,
    onRemoveKey: noop,
    onScopeChange: (scope) => setView((current) => ({ ...current, scope })),
    onSaveVariable: saved,
    onRemoveVariable: noop,
    onSetStorageLimit: noop,
    onClearStorage: noop,
    onOpenArchived: (ref) => setView((current) => ({ ...current, openArchived: ref })),
    onMoreArchive: noop,
    onDeleteArchive: noop,
    onBackUp: noop,
    onRemoveDataChange: (isRemoving) => setView((current) => ({ ...current, isRemovingData: isRemoving })),
  };
  const environment: SettingsData["environment"] = hasVariables ? { status: "ready", data: environmentFor(view.scope) } : data.environment;
  return (
    <SettingsPanel
      section={section}
      onSectionChange={setSection}
      data={{ ...data, isAutoUpdate, environment, models }}
      view={view}
      failures={failures}
      actions={actions}
      now={FIXTURE_NOW}
      slots={slots}
      steps={{ "set-up-ceo": noop, "open-connections": noop, "open-agents": () => setSection("agents"), "new-quest": noop }}
    />
  );
}
