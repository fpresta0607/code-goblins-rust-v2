import { useState } from "react";
import type { Playbook } from "../../settings-api";
import { emptyPanel, type NextSteps } from "../empty-panels";
import { EmptyState } from "../empty-state";
import { Goblin } from "../goblin";
import type { Loadable } from "../loadable";
import { Loaded } from "../loaded";
import { PlaybookRow } from "../playbook-row";
import { playbookDetail, playbookPersonas } from "../playbook-view";

/** The saved graphs the CEO picks from. A playbook opens to its stages in order. */
export function PlaybooksSection({ playbooks, steps, onRetry }: { steps?: NextSteps; playbooks: Loadable<readonly Playbook[]>; onRetry: () => void }) {
  const [openId, setOpenId] = useState<string | null>(null);
  if (playbooks.status === "ready" && playbooks.data.length === 0) return <EmptyState {...emptyPanel("playbooks", steps)} />;
  return (
    <Loaded state={playbooks} unavailable="Playbooks are not reported yet" onRetry={onRetry}>
      {(list) => (
        <div className="-mx-2 grid gap-1">
          {list.map((playbook) => {
            const personas = playbookPersonas(playbook);
            const isOpen = playbook.id === openId;
            return (
              <div key={playbook.id} className="grid gap-1">
                <PlaybookRow name={playbook.title} detail={playbookDetail(playbook)} personas={personas} isOpen={isOpen} onSelect={() => setOpenId(isOpen ? null : playbook.id)} />
                {isOpen && (
                  <ol aria-label={`${playbook.title} stages`} className="grid gap-1 pb-2 pl-8">
                    {playbook.stages.map((stage, index) => (
                      <li key={stage.id} className="flex items-center gap-2 text-muted">
                        <Goblin persona={personas[index]} state="idle" size="sm" />
                        {stage.title}
                      </li>
                    ))}
                  </ol>
                )}
              </div>
            );
          })}
        </div>
      )}
    </Loaded>
  );
}
