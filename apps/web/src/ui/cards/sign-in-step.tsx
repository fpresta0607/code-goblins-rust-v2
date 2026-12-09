import { Fragment } from "react";
import { Icon } from "../../Icon";
import type { SignInMethod } from "../../settings-api";
import { IconButton } from "../icon-button";
import { linkHost } from "../sign-in-outcome";
import { StateLine } from "../state-line";
import { TextButton } from "../text-button";
import { AccountLine } from "./account-line";

export type SignInStepView =
  | { kind: "pending"; url: string | null; failure: string; onOpenTerminal: () => void }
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
  const { url } = step;
  const host = url === null ? null : linkHost(url);
  return (
    <div data-feature="sign-in-terminal" className="grid gap-1 pl-8">
      <ol aria-label={`${agentName} sign-in`} className="grid gap-1">
        <li className={STEP_CLASSES}>
          <span className={NUMBER_CLASSES}>1</span>
          <span className="min-w-0 flex-1">Finish in the terminal</span>
          <IconButton icon="terminal" label="Open terminal" onClick={step.onOpenTerminal} />
        </li>
        {url !== null && (
          <li data-feature="sign-in-link" className={STEP_CLASSES}>
            <span className={NUMBER_CLASSES}>2</span>
            <span className="min-w-0 flex-1 font-semibold wrap-anywhere">
              {host?.split(".").map((label, index) => (
                <Fragment key={index}>
                  {index > 0 && <wbr />}
                  {index > 0 && "."}
                  {label}
                </Fragment>
              ))}
            </span>
            <a
              href={url}
              target="_blank"
              rel="noopener noreferrer"
              aria-label={`Open ${host}`}
              className="inline-flex h-control-md flex-none items-center gap-1 rounded-control px-3 font-semibold text-text no-underline transition-colors hover:bg-tint motion-reduce:transition-none"
            >
              <Icon name="external" />
              Open
            </a>
            <IconButton icon="copy" label="Copy address" onClick={() => void navigator.clipboard.writeText(url)} />
          </li>
        )}
      </ol>
      {step.failure && <StateLine kind="error" text={step.failure} />}
    </div>
  );
}
