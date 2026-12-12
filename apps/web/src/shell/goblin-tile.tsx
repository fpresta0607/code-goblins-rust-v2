import { useMemo, useRef } from "react";
import { projectOfChat } from "../chat-session";
import { chatContext } from "../chat-usage";
import type { DictationPane } from "../dictation";
import { Icon } from "../Icon";
import { stepTextZoom } from "../text-zoom";
import { Composer } from "../ui/composer";
import { emptyPanel } from "../ui/empty-panels";
import { EmptyState } from "../ui/empty-state";
import { Goblin } from "../ui/goblin";
import { SENT_NOW_LINES } from "../ui/send-key-kind";
import { ContextGauge } from "../ui/usage/context-gauge";
import { useChatSession } from "../use-chat-session";
import { useMentionFiles } from "../use-mention-files";
import { useSlashMenu } from "../use-slash-menu";
import { CrewDetail } from "./crew-detail";
import { memberForChat, mentionGoblins, nameOrRole } from "./crew-model";
import { DictationLine } from "./dictation-line";
import { QueuedRow } from "./queued-row";
import { SessionStream } from "./session-stream";
import { useShell } from "./shell-context";
import { goblinShows } from "./shows-model";
import { StatusLine } from "./status-line";
import { TileFrame } from "./tile-frame";
import { useComposerDictation } from "./use-composer-dictation";
import { useComposerPreferences } from "./use-composer-preferences";
import { useShellRun } from "./use-shell-run";

/** One goblin's live session: its stream and one field to message it. Closing the tile never stops the goblin. */
export function GoblinTile({ tileId, chatId }: { tileId: string; chatId: string }) {
  const { api, token, projects, chats, crew, crewSources, drafts, attachments, intents, isFresh, refresh, isPhone, away, openUsage, dictation, shows, tiles } = useShell();
  const chat = chats.find((candidate) => candidate.id === chatId);
  const member = memberForChat(chatId, crewSources);
  const dockRef = useRef<HTMLDivElement>(null);
  const runCommand = useShellRun(chat, tileId);
  const session = useChatSession({ api, chat, isConnected: isFresh, drafts, attachments, intents, runCommand, onChanged: refresh });
  const slash = useSlashMenu(api, chat, session.draft, session.setDraft);
  const projectId = projectOfChat(chat, projects);
  const mention = { ...useMentionFiles(token, projectId, session.draft), goblins: mentionGoblins(crew) };
  const pane = useMemo<DictationPane>(() => ({ kind: "tile", tileId }), [tileId]);
  const voice = useComposerDictation(dictation, { key: chat?.id, pane, projectId, draft: session.draft, setDraft: session.setDraft });
  const sendKeys = useComposerPreferences();
  const ownShows = useMemo(() => goblinShows(shows, chatId), [shows, chatId]);

  if (!chat || !member) {
    return (
      <TileFrame tileId={tileId} data-feature="goblin" lead={<Icon name="question" />} name="Goblin">
        {crewSources.chats.length === 0 && !isFresh ? (
          <StatusLine text="Looking for this goblin" className="p-4" />
        ) : (
          <EmptyState {...emptyPanel("goblin-gone", { "open-crew": () => tiles.choose(tileId, { kind: "crew" }) })} />
        )}
      </TileFrame>
    );
  }

  const placeholder = `Message ${nameOrRole(member)}`;
  const onStop = session.canStop ? session.stop : undefined;
  const context = chatContext({ chatId: chat.id, quest: member.title, goblinName: nameOrRole(member), persona: member.persona }, chat.usage, chat.compaction);
  const failure = session.error || slash.error;
  const sentNow = session.sentNow && SENT_NOW_LINES[session.sentNow];

  return (
    <TileFrame
      tileId={tileId}
      data-feature="goblin"
      lead={<Goblin persona={member.persona} state={member.state} size="sm" />}
      name={member.title}
      detail={<CrewDetail member={member} />}
      onKeyDown={(event) => stepTextZoom(event, localStorage, document.documentElement)}
      meter={context && <ContextGauge context={context} onOpen={() => openUsage(chat.id)} />}
      footer={
        <div className="flex-none">
          {sentNow && <StatusLine tone={sentNow.tone} text={sentNow.text} className="px-4 pb-2" />}
          {failure && <StatusLine tone="danger" text={failure} className="px-4 pb-2" />}
          <DictationLine voice={voice} className="px-4 pb-2" />
          <div ref={dockRef} className={isPhone ? "dock-safe px-3" : "composer-dock"}>
            <Composer
              variant="dock"
              mode={away.mode}
              draft={session.draft}
              placeholder={placeholder}
              canSend={session.canSend}
              slash={slash}
              mention={mention}
              history={session.history}
              isCommand={session.isCommand}
              onDraftChange={session.setDraft}
              onModeSwitch={away.switchMode}
              attachments={session.attached}
              isWaitingForTurn={session.isWaitingForTurn}
              onSend={session.send}
              onSendNow={session.canSendNow ? session.sendNow : undefined}
              sendKeys={sendKeys}
              onStop={onStop}
              onDictate={voice.onDictate}
              dictationPhase={voice.phase}
            />
          </div>
        </div>
      }
    >
      <SessionStream
        isDense
        chat={chat}
        speaker={{ persona: member.persona, name: nameOrRole(member) }}
        empty={{ ...emptyPanel("goblin", { "message-goblin": () => dockRef.current?.querySelector("textarea")?.focus() }), persona: member.persona }}
        onBack={tiles.backFrom(tileId)}
        hasTrailing={session.queued.length > 0}
        shows={ownShows}
        onPickChoice={(option) => session.setDraft(session.draft ? `${session.draft}\n${option}` : option)}
        trailing={session.queued.map((message) => (
          <QueuedRow
            key={message.id}
            message={message}
            isBusy={session.isBusy}
            edit={session.editOf(message)}
            onEdit={(text) => session.editQueued(message, text)}
            onSave={() => session.saveEdit(message)}
            onSendNext={() => session.actOnQueued(message, "send_next")}
            onCancel={() => session.actOnQueued(message, "cancel")}
          />
        ))}
      />
    </TileFrame>
  );
}
