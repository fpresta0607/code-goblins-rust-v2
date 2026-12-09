import { mergeEnvironment } from "../ui/environment-rules";
import { EnvironmentFixture } from "./environment-fixture";
import { ENVIRONMENT_SHARED, ENVIRONMENT_WAITING } from "./settings-fixtures";
import { StateGrid } from "./state-grid";
import { StateTile } from "./state-tile";

const ATLAS = { kind: "project", project_id: "atlas" } as const;
const WAITING_VIEW = { variables: mergeEnvironment(ENVIRONMENT_SHARED.variables, ENVIRONMENT_WAITING.variables), requests: ENVIRONMENT_WAITING.requests };

export function EnvironmentStates() {
  return (
    <StateGrid title="Environment">
      <StateTile icon="settings" name="Settings" detail="no variables">
        <EnvironmentFixture initialScope={{ kind: "all_projects" }} view={{ variables: [], requests: [] }} />
      </StateTile>
      <StateTile icon="settings" name="Settings" detail="plain and secret">
        <EnvironmentFixture initialScope={ATLAS} />
      </StateTile>
      <StateTile icon="settings" name="Settings" detail="quest waiting">
        <EnvironmentFixture initialScope={ATLAS} view={WAITING_VIEW} />
      </StateTile>
      <StateTile icon="settings" name="Settings" detail="save failed">
        <EnvironmentFixture initialScope={ATLAS} isSaveRefused seededForm={{ name: "DATABASE_URL", failure: "Not saved: the keychain is locked" }} />
      </StateTile>
    </StateGrid>
  );
}
