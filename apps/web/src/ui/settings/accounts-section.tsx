import { Icon } from "../../Icon";
import type { Account, AgentModels } from "../../settings-api";
import { groupAccounts } from "../account-groups";
import { AccountLine } from "../cards/account-line";
import { ListGroup } from "../list-group";
import { LoadLine } from "../load-line";
import type { Loadable } from "../loadable";
import { StateLine } from "../state-line";
import { AccountRow } from "./account-row";

type AccountsSectionProps = {
  accounts: Loadable<readonly Account[]>;
  models: Loadable<AgentModels>;
  openAccountId: string | null;
  failure?: string;
  isBusy?: boolean;
  now: number;
  onOpenAccount: (accountId: string | null) => void;
  onSignIn: (agentId: string, accountId?: string) => void;
  onRetry: () => void;
  onRetryModels: () => void;
};

/** Every account under its provider. More than one account of a provider sits in the same group. */
export function AccountsSection({ accounts, models, openAccountId, failure, isBusy = false, now, onOpenAccount, onSignIn, onRetry, onRetryModels }: AccountsSectionProps) {
  if (accounts.status !== "ready" || accounts.data.length === 0) {
    return (
      <ListGroup label="Accounts">
        {accounts.status === "ready" ? <StateLine kind="note" text="No accounts yet" /> : <LoadLine state={accounts} unavailable="Accounts are not reported yet" onRetry={onRetry} />}
        {failure && <StateLine kind="error" text={failure} />}
      </ListGroup>
    );
  }
  return (
    <>
      {groupAccounts(accounts.data).map((group) => (
        <ListGroup key={group.provider} label={group.providerName}>
          {group.accounts.map((account) => (
            <AccountRow
              key={account.id}
              account={account}
              models={models}
              isOpen={account.id === openAccountId}
              now={now}
              onToggle={() => onOpenAccount(account.id === openAccountId ? null : account.id)}
              isBusy={isBusy}
              onSignIn={() => onSignIn(account.agent_id, account.id)}
              onRetryModels={onRetryModels}
            />
          ))}
          <AccountLine lead={<Icon name="plus" className="mx-1 size-icon-lg text-muted" />} name="Add an account" onSelect={() => onSignIn(group.accounts[0].agent_id)} />
        </ListGroup>
      ))}
      {failure && <StateLine kind="error" text={failure} />}
    </>
  );
}
