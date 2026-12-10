import type { GoblinContext, UsageReport } from "../settings-api";
import type { Loadable } from "../ui/loadable";
import { UsagePanel } from "../ui/usage/usage-panel";
import { noop } from "./fixtures";
import { FIXTURE_NOW } from "./settings-fixtures";
import { StateTile } from "./state-tile";

type UsageStateTileProps = { detail: string; usage: Loadable<UsageReport>; contexts: Loadable<readonly GoblinContext[]>; openChatId?: string };

export function UsageStateTile({ detail, usage, contexts, openChatId }: UsageStateTileProps) {
  return (
    <StateTile isBare icon="gauge" name="Usage" detail={detail}>
      <UsagePanel usage={usage} contexts={contexts} now={FIXTURE_NOW} openChatId={openChatId} steps={{ "new-quest": noop }} onCompact={noop} onRetryUsage={noop} onRetryContexts={noop} />
    </StateTile>
  );
}
