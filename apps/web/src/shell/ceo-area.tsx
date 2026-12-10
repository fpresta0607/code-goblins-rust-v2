import type { ReactNode } from "react";
import { Goblin } from "../ui/goblin";
import type { GoblinState } from "../ui/goblin-art";
import { projectOfChat } from "../chat-session";
import { CEO_PANE } from "../dictation";
import { useChatSession } from "../use-chat-session";
import { useMentionFiles } from "../use-mention-files";
import { useSlashMenu } from "../use-slash-menu";
import type { Chat } from "../workspace-api";
import { CeoColumn } from "./ceo-column";
import { mentionGoblins } from "./crew-model";
import type { HomeBlocker } from "./home-composer";
import { HomeStage } from "./home-stage";
import { PhoneHome } from "./phone-home";
import { PhoneTopBar } from "./phone-top-bar";
import { useShell } from "./shell-context";
import { useComposerDictation } from "./use-composer-dictation";
import { useShellRun } from "./use-shell-run";
import { Workbench } from "./workbench";

type CeoAreaProps = {
  chat: Chat | undefined;
  view: "home" | "chat";
  ceoState: GoblinState;
  blocker: HomeBlocker | null;
  connectionError: string;
  focusRevision: number;
  alert: ReactNode;
  onSent: () => void;
  onOpenConversation: () => void;
};

/** The CEO's one conversation in whichever view shows it: Home, the column beside the tiles, or the phone. */
export function CeoArea({ chat, view, ceoState, blocker, connectionError, focusRevision, alert, onSent, onOpenConversation }: CeoAreaProps) {
  const { api, token, projects, crew, drafts, attachments, intents, isFresh, refresh, isPhone, showHome, dictation } = useShell();
  const runCommand = useShellRun(chat, null);
  const session = useChatSession({ api, chat, isConnected: isFresh, drafts, attachments, intents, runCommand, onChanged: refresh });
  const slash = useSlashMenu(api, chat, session.draft, session.setDraft);
  const projectId = projectOfChat(chat, projects);
  const mention = { ...useMentionFiles(token, projectId, session.draft), goblins: mentionGoblins(crew) };
  const voice = useComposerDictation(dictation, { key: chat?.id, pane: CEO_PANE, projectId, draft: session.draft, setDraft: session.setDraft });
  const homeSession = {
    ...session,
    send: () => {
      if (!session.canSend) return;
      session.send();
      onSent();
    },
  };
  const column = <CeoColumn chat={chat} session={session} slash={slash} mention={mention} voice={voice} blocker={blocker} connectionError={connectionError} focusRevision={focusRevision} />;

  if (isPhone && view === "home") {
    return (
      <PhoneHome
        session={homeSession}
        slash={slash}
        mention={mention}
        voice={voice}
        ceoState={ceoState}
        blocker={blocker}
        connectionError={connectionError}
        hasCeoConversation={(chat?.turns.length ?? 0) > 0}
        onOpenCeo={onOpenConversation}
      />
    );
  }
  if (isPhone) {
    return (
      <>
        <PhoneTopBar lead={<Goblin persona="ceo" state={ceoState} size="sm" />} name="CEO" detail="all projects" onBack={showHome} />
        <div className="min-h-0 flex-1">{column}</div>
      </>
    );
  }
  if (view === "home") {
    return <HomeStage session={homeSession} slash={slash} mention={mention} voice={voice} ceoState={ceoState} blocker={blocker} connectionError={connectionError} focusRevision={focusRevision} alert={alert} />;
  }
  return <Workbench ceoColumn={column} />;
}
