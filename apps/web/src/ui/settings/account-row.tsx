import { Icon } from "../../Icon";
import type { Account, AgentDefaults, AgentModels } from "../../settings-api";
import { accountDetail, accountName, isAtLimit } from "../account-groups";
import { AccountLine } from "../cards/account-line";
import type { Loadable } from "../loadable";
import { spendingLimit } from "../secret-mask";
import { TextButton } from "../text-button";
import { AccountModels } from "./account-models";

type AccountRowProps = {
  account: Account;
  /** The open account's models. */
  models: Loadable<AgentModels>;
  isOpen: boolean;
  now: number;
  onToggle: () => void;
  isBusy?: boolean;
  onSignIn: () => void;
  onSetDefaults?: (defaults: AgentDefaults) => void;
  onRetryModels: () => void;
};

/** One account: who it is, how it is charged and its use against its limit. A signed-in account opens to its models. */
export function AccountRow({ account, models, isOpen, now, isBusy = false, onToggle, onSignIn, onSetDefaults, onRetryModels }: AccountRowProps) {
  const name = accountName(account);
  const usage = accountDetail(account, now);
  const detail = account.billing === "per_use" ? `${usage}. ${spendingLimit(account.provider_name)}` : usage;
  if (account.state === "signed_out") {
    return (
      <AccountLine harness={account.provider} name={name} detail={detail}>
        <TextButton aria-label={`Sign in ${name}`} disabled={isBusy} onClick={onSignIn}>
          Sign in
        </TextButton>
      </AccountLine>
    );
  }
  return (
    <>
      <AccountLine harness={account.provider} name={name} detail={detail} onSelect={onToggle} isOpen={isOpen}>
        {isAtLimit(account) ? (
          <span role="img" aria-label="limit reached" className="text-waiting">
            <Icon name="alert" />
          </span>
        ) : (
          <span role="img" aria-label="signed in" className="text-working">
            <Icon name="check" />
          </span>
        )}
      </AccountLine>
      {isOpen && <AccountModels state={models} isBusy={isBusy} onSetDefaults={onSetDefaults} onRetry={onRetryModels} />}
    </>
  );
}
