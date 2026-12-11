import { KeysSection } from "../ui/settings/keys-section";
import { AgentsFixture } from "./agents-fixture";
import { noop } from "./fixtures";
import { saved } from "./settings-data";
import { ACCOUNTS, ACCOUNTS_AT_LIMIT, ACCOUNT_ONE, AGENTS, AGENTS_EVERY_STATE, AGENT_UPDATE, KEYS, OPEN_ACCOUNT_ID } from "./settings-fixtures";
import { StateGrid } from "./state-grid";
import { StateTile } from "./state-tile";

export function AccountsStates() {
  return (
    <StateGrid title="Agents, accounts and keys">
      <StateTile icon="settings" name="Settings" detail="one account">
        <AgentsFixture agents={AGENTS} accounts={ACCOUNT_ONE} />
      </StateTile>
      <StateTile icon="settings" name="Settings" detail="several accounts">
        <AgentsFixture agents={AGENTS} accounts={ACCOUNTS} />
      </StateTile>
      <StateTile icon="settings" name="Settings" detail="plan at its limit">
        <AgentsFixture agents={AGENTS} accounts={ACCOUNTS_AT_LIMIT} />
      </StateTile>
      <StateTile icon="settings" name="Settings" detail="models">
        <AgentsFixture agents={AGENTS} accounts={ACCOUNT_ONE} openAccountId={OPEN_ACCOUNT_ID} />
      </StateTile>
      <StateTile icon="settings" name="Settings" detail="update available">
        <AgentsFixture agents={AGENTS} updates={[AGENT_UPDATE]} />
      </StateTile>
      <StateTile icon="settings" name="Settings" detail="a press in flight">
        <AgentsFixture agents={AGENTS} updates={[AGENT_UPDATE]} isMoreOpen isBusy />
      </StateTile>
      <StateTile icon="settings" name="Settings" detail="more agents">
        <AgentsFixture agents={AGENTS} isMoreOpen />
      </StateTile>
      <StateTile icon="settings" name="Settings" detail="agent states">
        <AgentsFixture agents={AGENTS_EVERY_STATE} available={[]} />
      </StateTile>
      <StateTile icon="settings" name="Settings" detail="key missing">
        <KeysSection keys={{ status: "ready", data: KEYS }} openProvider="elevenlabs" onSave={saved} onRemove={noop} onRetry={noop} />
      </StateTile>
    </StateGrid>
  );
}
