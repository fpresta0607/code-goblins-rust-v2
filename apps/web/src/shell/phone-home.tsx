import { Goblin } from "../ui/goblin";
import type { GoblinState } from "../ui/goblin-art";
import { joinClasses } from "../ui/join-classes";
import { PixelHeading } from "../ui/pixel-heading";
import type { ComposerMention, ComposerSlash } from "../ui/composer";
import type { ChatSession } from "../use-chat-session";
import { HomeComposer, type HomeBlocker } from "./home-composer";
import { PhoneFaces } from "./phone-faces";
import { PhoneTopBar } from "./phone-top-bar";
import { useShell } from "./shell-context";
import type { ComposerVoice } from "./use-composer-dictation";

type PhoneHomeProps = {
  session: ChatSession;
  slash: ComposerSlash & { error: string };
  mention: ComposerMention;
  voice: ComposerVoice;
  ceoState: GoblinState;
  blocker: HomeBlocker | null;
  connectionError: string;
  hasCeoConversation: boolean;
  onOpenCeo: () => void;
};

/** Home on a phone: one top bar, the greeting, the composer and the crew as faces. */
export function PhoneHome({ session, slash, mention, voice, ceoState, blocker, connectionError, hasCeoConversation, onOpenCeo }: PhoneHomeProps) {
  const { away } = useShell();
  return (
    <>
      <PhoneTopBar name="Goblins" />
      <div data-feature="home" className={joinClasses("grid min-h-0 flex-1 grid-cols-1 content-center-safe justify-items-center gap-4 overflow-auto px-4 pt-4 dock-safe", away.mode === "away" ? "wall-away-phone" : "wall-home-phone")}>
        <Goblin persona="ceo" state={ceoState} size="lg" isLive />
        <PixelHeading as="h1" size="xl" className="text-center">
          {blocker?.isFirstRun ? "Welcome to the workshop" : "What are we building?"}
        </PixelHeading>
        <HomeComposer session={session} slash={slash} mention={mention} voice={voice} blocker={blocker} connectionError={connectionError} focusRevision={0} />
        <PhoneFaces ceoState={ceoState} hasCeoConversation={hasCeoConversation} onOpenCeo={onOpenCeo} />
      </div>
    </>
  );
}
