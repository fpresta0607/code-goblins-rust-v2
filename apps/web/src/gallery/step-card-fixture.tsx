import { useState } from "react";
import { StepCard } from "../ui/cards/step-card";
import { STEP_FACTS } from "./card-fixtures";
import { noop } from "./fixtures";

export function StepCardFixture({ kind }: { kind: "sign-in" | "key" }) {
  const [secret, setSecret] = useState("");
  if (kind === "key") {
    return (
      <StepCard
        persona="designer"
        title="Iris needs a key to make images"
        account={{ harness: "openrouter", name: "OpenRouter", detail: "your Claude plan cannot make images" }}
        steps={[
          { kind: "text", id: "get", text: "Get a key", isDone: false, action: { icon: "external", label: "Open OpenRouter", onClick: noop } },
          { kind: "secret", id: "key", placeholder: "Paste the key", value: secret, onChange: setSecret },
        ]}
        facts={STEP_FACTS}
        confirmLabel="Save"
        onSkip={noop}
        onConfirm={noop}
      />
    );
  }
  return (
    <StepCard
      persona="integrations"
      title="Sign in to Vercel"
      steps={[
        { kind: "text", id: "open", text: "Open the sign-in page", isDone: true },
        { kind: "text", id: "approve", text: "Approve the code on your phone", isDone: false, action: { icon: "external", label: "Open Vercel", onClick: noop } },
        { kind: "secret", id: "token", placeholder: "Paste the deploy token", value: secret, onChange: setSecret },
      ]}
      facts={STEP_FACTS}
      confirmLabel="Done"
      onSkip={noop}
      onConfirm={noop}
    />
  );
}
