import { GoblinContextFixture } from "./goblin-context-fixture";
import { CONTEXT_AS_REPORTED, CONTEXTS, USAGE_EMPTY, USAGE_UNSOURCED } from "./settings-fixtures";
import { StateGrid } from "./state-grid";
import { UsageStateTile } from "./usage-state-tile";

const LOADING = { status: "loading" } as const;
const UNAVAILABLE = { status: "unavailable" } as const;
const FAILED = { status: "error", message: "The controller did not answer" } as const;
const DEPLOY = CONTEXTS[2];

export function UsageStates() {
  return (
    <StateGrid title="Usage states">
      <UsageStateTile detail="empty" usage={{ status: "ready", data: USAGE_EMPTY }} contexts={{ status: "ready", data: [] }} />
      <UsageStateTile detail="loading" usage={LOADING} contexts={LOADING} />
      <UsageStateTile detail="error" usage={FAILED} contexts={FAILED} />
      <UsageStateTile detail="not served yet" usage={UNAVAILABLE} contexts={UNAVAILABLE} />
      <UsageStateTile detail="no documented source" usage={{ status: "ready", data: USAGE_UNSOURCED }} contexts={{ status: "ready", data: CONTEXTS.slice(3) }} />
      <UsageStateTile detail="context open" usage={{ status: "ready", data: USAGE_EMPTY }} contexts={{ status: "ready", data: CONTEXTS }} openChatId={DEPLOY.chat_id} />
      <GoblinContextFixture context={DEPLOY} />
      <GoblinContextFixture context={CONTEXT_AS_REPORTED} name="context as the agent reports it" />
    </StateGrid>
  );
}
