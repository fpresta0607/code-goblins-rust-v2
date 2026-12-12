import type { ReactNode } from "react";
import type { SetupAgent } from "../ui/cards/setup-agents-card";
import { SignInStep, type SignInStepView } from "../ui/cards/sign-in-step";
import { ready } from "../ui/loadable";
import { AgentsFixture } from "./agents-fixture";
import { noop } from "./fixtures";
import { GalleryGroup } from "./gallery-group";
import { SetupAgentsFixture } from "./setup-agents-fixture";
import { AGENT_SIGNING_IN, AGENTS, SIGN_IN_LINK, SIGN_IN_METHODS } from "./settings-fixtures";

const CLAUDE: SetupAgent = { id: "claude", name: "Claude Code", harness: "claude", status: "signed-in" };
const codex = (status: SetupAgent["status"]): SetupAgent => ({ id: "codex", name: "Codex", harness: "codex", status });

const PENDING: Extract<SignInStepView, { kind: "pending" }> = { kind: "pending", url: null, failure: "", onOpenTerminal: noop };
const LINK: SignInStepView = { ...PENDING, url: SIGN_IN_LINK };
const CHOOSE: SignInStepView = { kind: "choose", methods: SIGN_IN_METHODS, onChoose: noop };

function SignInState({ name, children }: { name: string; children: ReactNode }) {
  return (
    <div role="group" aria-label={`Sign-in: ${name}`} className="grid grid-cols-1 content-start">
      {children}
    </div>
  );
}

function SetupSignIn({ status, step, isBusy, failure }: { status: SetupAgent["status"]; step?: SignInStepView; isBusy?: boolean; failure?: string }) {
  return (
    <SetupAgentsFixture
      agents={ready({ shown: [CLAUDE, codex(status)], more: [] })}
      steps={step ? { codex: <SignInStep agentName="Codex" step={step} isBusy={isBusy} /> } : {}}
      isBusy={isBusy}
      failure={failure}
    />
  );
}

export function SignInStates() {
  return (
    <GalleryGroup title="Sign-in: each outcome of a press">
      <div className="wall-tile grid grid-cols-1 items-start gap-6 rounded-surface p-2 ring-1 ring-divider sm:p-6 xl:grid-cols-2">
        <SignInState name="under way in a terminal">
          <SetupSignIn status="signing-in" step={PENDING} />
        </SignInState>
        <SignInState name="a link to open">
          <SetupSignIn status="signing-in" step={LINK} />
        </SignInState>
        <SignInState name="a link while the agent signs in">
          <SetupSignIn status="signing-in" step={{ kind: "link", url: SIGN_IN_LINK, failure: "" }} />
        </SignInState>
        <SignInState name="the link not read">
          <SetupSignIn status="signing-in" step={{ ...PENDING, failure: "The controller returned a response this screen does not understand." }} />
        </SignInState>
        <SignInState name="choose a way">
          <SetupSignIn status="found" step={CHOOSE} />
        </SignInState>
        <SignInState name="a choice in flight">
          <SetupSignIn status="found" step={CHOOSE} isBusy />
        </SignInState>
        <SignInState name="refused with the agent's words">
          <SetupSignIn status="found" step={{ kind: "refused", reason: "the code expired", onSignIn: noop }} />
        </SignInState>
        <SignInState name="refused without words">
          <SetupSignIn status="found" step={{ kind: "refused", reason: null, onSignIn: noop }} />
        </SignInState>
        <SignInState name="a retry in flight">
          <SetupSignIn status="found" step={{ kind: "refused", reason: "the code expired", onSignIn: noop }} isBusy />
        </SignInState>
        <SignInState name="signed in">
          <SetupSignIn status="signed-in" />
        </SignInState>
        <SignInState name="a reply not understood">
          <SetupSignIn status="found" failure="The controller returned a response this screen does not understand." />
        </SignInState>
        <SignInState name="Settings, a link to open">
          <AgentsFixture agents={[AGENTS[0], AGENT_SIGNING_IN]} available={[]} steps={{ [AGENT_SIGNING_IN.id]: <SignInStep agentName={AGENT_SIGNING_IN.name} step={LINK} /> }} />
        </SignInState>
      </div>
    </GalleryGroup>
  );
}
