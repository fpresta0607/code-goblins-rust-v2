import { Icon } from "../Icon";
import { monthName } from "../ui/figure-format";
import { Goblin } from "../ui/goblin";
import { PanelBody } from "../ui/panel-body";
import { Tile } from "../ui/tile";
import { ContextMeter } from "../ui/usage/context-meter";
import { UsagePanel } from "../ui/usage/usage-panel";
import { noop } from "./fixtures";
import { CONTEXTS, FIXTURE_NOW, USAGE } from "./settings-fixtures";
import { TilePairScene } from "./tile-pair-scene";

export function UsageScene() {
  return (
    <TilePairScene
      title="Usage"
      prompt="How much have we spent this month?"
      reply="18 dollars on OpenRouter and 6 on GitHub Actions. Your main Claude plan is at 62 percent of its week, and the second one is spent until Thursday."
      openIds={["ceo", "login"]}
    >
      <Tile lead={<Icon name="gauge" />} name="Usage" detail={monthName(USAGE.month)} onNewTile={noop} onClose={noop}>
        <UsagePanel
          usage={{ status: "ready", data: USAGE }}
          contexts={{ status: "ready", data: CONTEXTS }}
          now={FIXTURE_NOW}
          onCompact={noop}
          onRetryUsage={noop}
          onRetryContexts={noop}
        />
      </Tile>
      <Tile lead={<Goblin persona="builder" state="working" size="sm" />} name="Login tests" detail="context" onNewTile={noop} onClose={noop}>
        <PanelBody>
          <ContextMeter context={CONTEXTS[0]} onCompact={noop} />
        </PanelBody>
      </Tile>
    </TilePairScene>
  );
}
