import { useState } from "react";
import type { Account } from "../settings-api";
import { AccountsSection } from "../ui/settings/accounts-section";
import { noop } from "./fixtures";
import { FIXTURE_NOW, MODELS } from "./settings-fixtures";

export function AccountsFixture({ accounts, openAccountId }: { accounts: readonly Account[]; openAccountId?: string }) {
  const [openId, setOpenId] = useState<string | null>(openAccountId ?? null);
  return (
    <AccountsSection
      accounts={{ status: "ready", data: accounts }}
      models={{ status: "ready", data: MODELS }}
      openAccountId={openId}
      now={FIXTURE_NOW}
      onOpenAccount={setOpenId}
      onSignIn={noop}
      onRetry={noop}
      onRetryModels={noop}
    />
  );
}
