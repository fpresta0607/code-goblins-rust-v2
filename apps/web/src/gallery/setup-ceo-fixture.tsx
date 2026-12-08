import { useState } from "react";
import { SetupCeoCard } from "../ui/cards/setup-ceo-card";
import { CEO_CHOICES } from "./card-fixtures";
import { noop } from "./fixtures";

export function SetupCeoFixture() {
  const [selectedId, setSelectedId] = useState("opus");
  return <SetupCeoCard choices={CEO_CHOICES} selectedId={selectedId} onSelect={setSelectedId} onBack={noop} onStart={noop} />;
}
