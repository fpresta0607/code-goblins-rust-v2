import { useState } from "react";
import type { EnvironmentScope } from "../settings-api";
import { EnvironmentSection } from "../ui/settings/environment-section";
import type { EnvironmentView } from "../ui/settings/settings-types";
import { noop } from "./fixtures";
import { environmentFor, saved } from "./settings-data";
import { AGENTS, PROJECTS } from "./settings-fixtures";

const refused = () => Promise.reject(new Error("the keychain is locked"));

type EnvironmentFixtureProps = {
  initialScope: EnvironmentScope;
  /** Shown in place of the fixture variables of the scope. */
  view?: EnvironmentView;
  seededForm?: { name: string; failure?: string };
  /** Every save fails, as it does while the keychain is locked. */
  isSaveRefused?: boolean;
};

export function EnvironmentFixture({ initialScope, view, seededForm, isSaveRefused = false }: EnvironmentFixtureProps) {
  const [scope, setScope] = useState(initialScope);
  return (
    <EnvironmentSection
      projects={{ status: "ready", data: PROJECTS }}
      environment={{ status: "ready", data: view ?? environmentFor(scope) }}
      scope={scope}
      agents={AGENTS}
      seededForm={seededForm}
      onScopeChange={setScope}
      onSave={isSaveRefused ? refused : saved}
      onRemove={noop}
      onRetry={noop}
    />
  );
}
