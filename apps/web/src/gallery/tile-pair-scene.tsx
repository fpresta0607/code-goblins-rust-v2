import type { ReactNode } from "react";
import { CrewSidebar } from "./crew-sidebar";
import { WorkChat } from "./work-chat";
import { Wall } from "../ui/wall";

type TilePairSceneProps = { title: string; prompt: string; reply: string; openIds: readonly string[]; children: ReactNode };

/** Two tiles beside the CEO chat, sidebar collapsed. Below a desktop width only the tiles remain, one above the other. */
export function TilePairScene({ title, prompt, reply, openIds, children }: TilePairSceneProps) {
  return (
    <div className="grid gap-3">
      <h3 className="font-semibold text-muted">{title}</h3>
      <div className="grid overflow-hidden rounded-surface bg-canvas ring-1 ring-divider lg:h-scene lg:grid-app-collapsed">
        <div className="hidden lg:contents">
          <CrewSidebar isCollapsed openIds={openIds} commandCenterCount={0} />
        </div>
        <div className="relative isolate grid min-h-0 min-w-0 lg:grid-work-tiled">
          <Wall scene="working" isVeiled />
          <div className="hidden min-h-0 min-w-0 lg:grid">
            <WorkChat prompt={prompt} reply={reply} />
          </div>
          <div className="grid min-h-0 min-w-0 divide-y divide-divider lg:grid-cols-2 lg:divide-x lg:divide-y-0 lg:border-l lg:border-divider">{children}</div>
        </div>
      </div>
    </div>
  );
}
