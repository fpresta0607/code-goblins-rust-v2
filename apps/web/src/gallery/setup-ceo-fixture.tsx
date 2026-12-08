import { useState } from "react";
import { SetupCeoCard, type CeoChoice } from "../ui/cards/setup-ceo-card";
import { ready, type Loadable } from "../ui/loadable";
import { CEO_CHOICES } from "./card-fixtures";
import { noop } from "./fixtures";

type SetupCeoFixtureProps = { choices?: Loadable<readonly CeoChoice[]>; initialId?: string | null; failure?: string };

export function SetupCeoFixture({ choices = ready(CEO_CHOICES), initialId = "opus", failure }: SetupCeoFixtureProps) {
  const [selectedId, setSelectedId] = useState(initialId);
  return <SetupCeoCard choices={choices} selectedId={selectedId} canStart failure={failure} onSelect={setSelectedId} onBack={noop} onStart={noop} />;
}
