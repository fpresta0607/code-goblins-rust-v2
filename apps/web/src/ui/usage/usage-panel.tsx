import { useState } from "react";
import type { GoblinContext, UsageReport } from "../../settings-api";
import { emptyPanel, type NextSteps } from "../empty-panels";
import { EmptyState } from "../empty-state";
import { ListGroup } from "../list-group";
import { LoadLine } from "../load-line";
import type { Loadable } from "../loadable";
import { Loaded } from "../loaded";
import { PanelBody } from "../panel-body";
import { StateLine } from "../state-line";
import { isNothingUsed } from "../usage-figures";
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
  /** Where the empty panel's button leads. */
  steps?: NextSteps;
  /** Set when this panel was opened from another. */
  onBack?: () => void;
  onRetryUsage: () => void;
  onRetryContexts: () => void;
};

/** The body of the Usage tile: this month's spend and use, then how full each goblin's context is. */
export function UsagePanel({ usage, contexts, failure, now, openChatId, onCompact, steps, onBack, onRetryUsage, onRetryContexts }: UsagePanelProps) {
  const [openId, setOpenId] = useState<string | null>(openChatId ?? null);
  const isEmpty = usage.status === "ready" && isNothingUsed(usage.data) && contexts.status === "ready" && contexts.data.length === 0;
  if (isEmpty && !failure) return <EmptyState {...emptyPanel("usage", steps)} onBack={onBack} />;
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
    </PanelBody>
  );
}
