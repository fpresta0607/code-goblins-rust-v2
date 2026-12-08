import { useState } from "react";
import type { GoblinContext, UsageReport } from "../../settings-api";
import { FactList } from "../cards/fact-list";
import { ListGroup } from "../list-group";
import { LoadLine } from "../load-line";
import type { Loadable } from "../loadable";
import { Loaded } from "../loaded";
import { PanelBody } from "../panel-body";
import { StateLine } from "../state-line";
import { GoblinContextRow } from "./goblin-context-row";
import { MonthFigures } from "./month-figures";

type UsagePanelProps = {
  usage: Loadable<UsageReport>;
  contexts: Loadable<readonly GoblinContext[]>;
  /** What the last failed press said. */
  failure?: string;
  /** The time the figures are read at. */
  now: number;
  /** The goblin whose context starts open. */
  openChatId?: string;
  /** Absent where compacting on demand is not offered. */
  onCompact?: (chatId: string) => void;
  onRetryUsage: () => void;
  onRetryContexts: () => void;
};

/** The body of the Usage tile: this month's spend and use, then how full each goblin's context is. */
export function UsagePanel({ usage, contexts, failure, now, openChatId, onCompact, onRetryUsage, onRetryContexts }: UsagePanelProps) {
  const [openId, setOpenId] = useState<string | null>(openChatId ?? null);
  return (
    <PanelBody>
      {usage.status === "ready" ? (
        <MonthFigures report={usage.data} now={now} />
      ) : (
        <ListGroup label="This month">
          <LoadLine state={usage} unavailable="Usage is not reported yet" onRetry={onRetryUsage} />
        </ListGroup>
      )}
      <ListGroup label="Context">
        <Loaded state={contexts} unavailable="Context is not reported yet" onRetry={onRetryContexts}>
          {(list) =>
            list.length === 0 ? (
              <StateLine kind="note" text="No goblins at work" />
            ) : (
              list.map((context) => (
                <GoblinContextRow
                  key={context.chat_id}
                  context={context}
                  isOpen={context.chat_id === openId}
                  onToggle={() => setOpenId(context.chat_id === openId ? null : context.chat_id)}
                  onCompact={onCompact ? () => onCompact(context.chat_id) : undefined}
                />
              ))
            )
          }
        </Loaded>
        {failure && <StateLine kind="error" text={failure} />}
      </ListGroup>
      <FactList facts={[{ icon: "shield", text: "Figures come from each provider. Nothing is estimated." }]} />
    </PanelBody>
  );
}
