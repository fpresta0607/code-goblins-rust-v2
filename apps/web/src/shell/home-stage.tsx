import type { ReactNode } from "react";
import { Goblin } from "../ui/goblin";
import type { GoblinState } from "../ui/goblin-art";
import { IconButton } from "../ui/icon-button";
import { joinClasses } from "../ui/join-classes";
import { Keycap } from "../ui/keycap";
import { PixelHeading } from "../ui/pixel-heading";
import type { ComposerMention, ComposerSlash } from "../ui/composer";
import type { ChatSession } from "../use-chat-session";
import { HomeComposer, type HomeBlocker } from "./home-composer";
import { useShell } from "./shell-context";
import type { ComposerVoice } from "./use-composer-dictation";

type HomeStageProps = {
  session: ChatSession;
  slash: ComposerSlash & { error: string };
  mention: ComposerMention;
  voice: ComposerVoice;
  ceoState: GoblinState;
  blocker: HomeBlocker | null;
  connectionError: string;
  focusRevision: number;
  alert: ReactNode;
};

/** Home: the CEO's greeting and one composer over the workshop, and the Command Center button only while a card waits. */
export function HomeStage({ session, slash, mention, voice, ceoState, blocker, connectionError, focusRevision, alert }: HomeStageProps) {
  const { mode, decisions, openCommandCenter, tiles } = useShell();
  const waitingCount = decisions.queue.length;
  return (
    <div data-feature="home" className={joinClasses("relative grid h-full min-w-0 grid-cols-1 place-content-center-safe justify-items-center gap-6 overflow-auto p-8", mode === "away" ? "wall-away" : "wall-home")}>
      <div className="absolute top-4 right-4 flex items-center gap-4">
        {alert}
        <IconButton icon="plus" label="New tile" onClick={() => tiles.openLauncher(null)} />
      </div>
      <div className="grid grid-cols-1 justify-items-center gap-2">
        <Goblin persona="ceo" state={ceoState} size="hero" isLive />
        <PixelHeading as="h1" size="hero" className="text-center">
          {blocker?.isFirstRun ? "Welcome to the workshop" : "What are we building?"}
        </PixelHeading>
      </div>
      <HomeComposer session={session} slash={slash} mention={mention} voice={voice} blocker={blocker} connectionError={connectionError} focusRevision={focusRevision} />
      {waitingCount > 0 && (
        <Keycap isLarge icon="inbox" count={waitingCount} aria-label={`Command Center, ${waitingCount} waiting`} data-feature="command-center-button" onClick={openCommandCenter}>
          Command Center
        </Keycap>
      )}
    </div>
  );
}
