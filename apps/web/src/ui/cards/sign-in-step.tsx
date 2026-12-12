import { Icon } from "../../Icon";
import type { SignInForward, SignInMethod } from "../../settings-api";
import { IconButton } from "../icon-button";
import { StateLine } from "../state-line";
import { TextButton } from "../text-button";
import { AccountLine } from "./account-line";
import { SignInLinkRow } from "./sign-in-link-row";

export type SignInStepView =
  | { kind: "pending"; url: string | null; failure: string; onOpenTerminal: () => void }
  | { kind: "link"; url: string | null; forward?: SignInForward; failure: string }
  | { kind: "choose"; methods: readonly SignInMethod[]; onChoose: (methodId: string) => void }
  | { kind: "refused"; reason: string | null; onSignIn: () => void };

type SignInStepProps = { agentName: string; step: SignInStepView; isBusy?: boolean };

const STEP_CLASSES = "flex min-h-control-lg items-center gap-3";
const NUMBER_CLASSES = "w-4 flex-none font-display text-lg leading-none text-muted";

export function SignInStep({ agentName, step, isBusy = false }: SignInStepProps) {
  if (step.kind === "choose") {
    return (
      <div role="group" aria-label={`Ways to sign in ${agentName}`} data-feature="sign-in-methods" className="grid gap-1 pl-8">
        {step.methods.map((method) => (
          <AccountLine
            key={method.id}
            lead={<Icon name={method.kind === "terminal" ? "terminal" : "key"} className="mx-1 size-icon-lg text-muted" />}
            name={method.name}
            detail={method.description ?? undefined}
          >
            <TextButton aria-label={`Sign in ${agentName} with ${method.name}`} disabled={isBusy} onClick={() => step.onChoose(method.id)}>
              Sign in
            </TextButton>
          </AccountLine>
        ))}
      </div>
    );
  }
  if (step.kind === "refused") {
    return (
      <div role="status" data-feature="sign-in-refused" className="flex min-h-control-md items-center gap-2 pl-8">
        <Icon name="warning" className="flex-none text-danger" />
        <span className="min-w-0 flex-1 text-danger wrap-anywhere">{step.reason ?? "Not signed in"}</span>
        <TextButton aria-label={`Sign in ${agentName}`} disabled={isBusy} onClick={step.onSignIn}>
          Sign in
        </TextButton>
      </div>
    );
  }
  if (step.kind === "link") {
    return (
      <div className="grid gap-1 pl-8">
        {step.url !== null && (
          <ol aria-label={`${agentName} sign-in`} className="grid gap-1">
            <SignInLinkRow key={step.forward?.attempt} url={step.url} number={1} forward={step.forward} />
          </ol>
        )}
        {step.failure && <StateLine kind="error" text={step.failure} />}
      </div>
    );
  }
  return (
    <div data-feature="sign-in-terminal" className="grid gap-1 pl-8">
      <ol aria-label={`${agentName} sign-in`} className="grid gap-1">
        <li className={STEP_CLASSES}>
          <span className={NUMBER_CLASSES}>1</span>
          <span className="min-w-0 flex-1">Finish in the terminal</span>
          <IconButton icon="terminal" label="Open terminal" onClick={step.onOpenTerminal} />
        </li>
        {step.url !== null && <SignInLinkRow url={step.url} number={2} />}
      </ol>
      {step.failure && <StateLine kind="error" text={step.failure} />}
    </div>
  );
}
