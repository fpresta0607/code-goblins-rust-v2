import { useState } from "react";
import type { GoblinContext } from "../settings-api";
import { Goblin } from "../ui/goblin";
import { PanelBody } from "../ui/panel-body";
import { Tile } from "../ui/tile";
import { ContextGauge } from "../ui/usage/context-gauge";
import { ContextMeter } from "../ui/usage/context-meter";
import { noop } from "./fixtures";

/** A goblin's tile with the context gauge in its title line, which opens to what fills the context. */
export function GoblinContextFixture({ context, name = "context gauge" }: { context: GoblinContext; name?: string }) {
  const [isOpen, setIsOpen] = useState(true);
  return (
    <div role="group" aria-label={`Goblin tile: ${name}`} className="grid content-start overflow-hidden rounded-surface ring-1 ring-divider">
      <Tile
        lead={<Goblin persona={context.persona} state="working" size="sm" />}
        name={context.quest}
        action={<ContextGauge context={context} isOpen={isOpen} onOpen={() => setIsOpen((current) => !current)} />}
        onClose={noop}
      >
        {isOpen && (
          <PanelBody>
            <ContextMeter context={context} onCompact={noop} />
          </PanelBody>
        )}
      </Tile>
    </div>
  );
}
