import type { ReactNode } from "react";
import { IconButton } from "../ui/icon-button";
import { Wall } from "../ui/wall";
import type { GoblinState } from "../ui/goblin-art";
import { projectOfChat } from "../chat-session";
import { CEO_PANE } from "../dictation";
import { useChatSession } from "../use-chat-session";
import { useMentionFiles } from "../use-mention-files";
import { useTurnObservation } from "../use-turn-observation";
import { useSlashMenu } from "../use-slash-menu";
import type { Chat } from "../workspace-api";
import { CeoColumn } from "./ceo-column";
import { mentionGoblins } from "./crew-model";
import type { HomeBlocker } from "./home-composer";
import { HomeStage } from "./home-stage";
import { PhoneFaces } from "./phone-faces";
import { PhoneTopBar } from "./phone-top-bar";
import { useShell } from "./shell-context";
import { useComposerDictation } from "./use-composer-dictation";
import { useShellRun } from "./use-shell-run";
import { Workbench } from "./workbench";

type CeoAreaProps = {
  chat: Chat | undefined;
  ceoState: GoblinState;
  blocker: HomeBlocker | null;
  connectionError: string;
  focusRevision: number;
  alert: ReactNode;
};

/** The CEO's one conversation in whichever view shows it: Home, the column beside the tiles, or the phone. */
export function CeoArea({ chat, ceoState, blocker, connectionError, focusRevision, alert }: CeoAreaProps) {
  const { api, token, projects, crew, drafts, attachments, intents, isFresh, refresh, isPhone, tiles, away, tour, firstRun, dictation } = useShell();
  const runCommand = useShellRun(chat, null);
  const session = useChatSession({ api, chat, isConnected: isFresh, drafts, attachments, intents, runCommand, onChanged: refresh });
  const slash = useSlashMenu(api, chat, session.draft, session.setDraft);
  const projectId = projectOfChat(chat, projects);
  const mention = { ...useMentionFiles(token, projectId, session.draft), goblins: mentionGoblins(crew) };
  const voice = useComposerDictation(dictation, { key: chat?.id, pane: CEO_PANE, projectId, draft: session.draft, setDraft: session.setDraft });
  const startup = chat?.turns.length === 1 && chat.turns[0].id === "ceo-startup-v1" ? chat.turns[0] : null;
  const journal = useTurnObservation(api, chat?.id ?? "", startup);
  const isStarting = (tour.kind === "card" && tour.isFirstRun) || (firstRun.isBusy && firstRun.step === "ceo");
  const isEmpty = startup?.state === "completed" && !journal.error && journal.events.length === 0 && session.queued.length === 0;
  const isOpening = !isStarting && (isEmpty && !journal.isComplete || (!chat && !blocker?.isFirstRun));
  const isAlone = isPhone || tiles.tiles.length === 0;
  const hasGreeting = isStarting || (isAlone && (blocker !== null || isEmpty));
  const scene = away.mode === "away" ? "afk" : hasGreeting ? "regular" : "working";
  const column = (
    <div className="relative isolate flex h-full min-h-0 min-w-0 flex-col" data-feature="home">
      {!isOpening && <Wall scene={scene} isVeiled={isPhone || !hasGreeting} />}
      {isPhone && <PhoneTopBar name="Goblins" />}
      {isPhone && <PhoneFaces />}
      {!isPhone && isAlone && (
        <div className="flex flex-none items-center justify-end gap-4 px-4 pt-4">
          {alert}
          <IconButton icon="plus" label="New tile" onClick={() => tiles.openLauncher(null)} />
        </div>
      )}
      {hasGreeting ? (
        <HomeStage session={session} slash={slash} mention={mention} voice={voice} ceoState={ceoState} blocker={isOpening && !blocker ? { text: "Opening the workshop", tone: "muted", isFirstRun: false } : blocker} connectionError={connectionError} focusRevision={focusRevision} />
      ) : (
        <div className="min-h-0 flex-1">
          <CeoColumn chat={chat} session={session} slash={slash} mention={mention} voice={voice} blocker={blocker} connectionError={connectionError} focusRevision={focusRevision} />
        </div>
      )}
    </div>
  );
  return isAlone ? column : <Workbench ceoColumn={column} />;
}
