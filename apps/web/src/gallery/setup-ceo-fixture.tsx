import { useState } from "react";
import { SetupCeoCard, type CeoChoice } from "../ui/cards/setup-ceo-card";
import { ready, type Loadable } from "../ui/loadable";
import { CEO_CHOICES } from "./card-fixtures";
import { noop } from "./fixtures";

type SetupCeoFixtureProps = { choices?: Loadable<readonly CeoChoice[]>; initialId?: string | null; isSetUp?: boolean; failure?: string };

export function SetupCeoFixture({ choices = ready(CEO_CHOICES), initialId = "opus", isSetUp = false, failure }: SetupCeoFixtureProps) {
  const [selectedId, setSelectedId] = useState(initialId);
  return <SetupCeoCard choices={choices} selectedId={selectedId} isSetUp={isSetUp} canStart failure={failure} onSelect={setSelectedId} onBack={noop} onStart={noop} />;
}
