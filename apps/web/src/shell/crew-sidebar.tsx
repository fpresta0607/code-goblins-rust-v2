import { CommandCenterButton } from "../ui/command-center-button";
import { nextMode } from "../ui/composer-mode";
import { CrewRow } from "../ui/crew-row";
import type { GoblinState } from "../ui/goblin-art";
import { joinClasses } from "../ui/join-classes";
import { NavRow } from "../ui/nav-row";
import { Wordmark } from "../ui/wordmark";
import { CrewDetail } from "./crew-detail";
import { crewLabel } from "./crew-model";
import { useShell } from "./shell-context";
import { StatusLine } from "./status-line";

type CrewSidebarProps = {
  isCollapsed: boolean;
  ceoState: GoblinState;
  ceoDetail: string;
  isCeoOpen: boolean;
  crewStatus: string | null;
  onToggleCollapsed: () => void;
  onNewQuest: () => void;
  onOpenCeo: () => void;
};

/** The crew: the CEO pinned on top, then one plain row per goblin. It collapses to a column of faces. */
export function CrewSidebar({ isCollapsed, ceoState, ceoDetail, isCeoOpen, crewStatus, onToggleCollapsed, onNewQuest, onOpenCeo }: CrewSidebarProps) {
  const { crew, decisions, mode, setMode, tiles, openGoblin, openCommandCenter } = useShell();
  const openChatIds = tiles.tiles.flatMap((tile) => (tile.content.kind === "goblin" ? [tile.content.chatId] : []));
  return (
    <aside aria-label="Crew" data-feature="crew-sidebar" className={joinClasses("flex h-full min-h-0 min-w-0 flex-col gap-1 border-r border-divider bg-sunk", isCollapsed ? "items-center px-1 py-3" : "p-3")}>
      <Wordmark isCollapsed={isCollapsed} data-feature="sidebar-wordmark" onToggle={onToggleCollapsed} />
      <NavRow icon="plus" label="New quest" isCollapsed={isCollapsed} data-feature="sidebar-new-quest" onClick={onNewQuest} />
      <NavRow icon="search" label="Search" hint="Ctrl K" isCollapsed={isCollapsed} data-feature="sidebar-search" onClick={() => tiles.openLauncher(null)} />
      <CommandCenterButton count={decisions.queue.length} isCollapsed={isCollapsed} data-feature="sidebar-command-center" onClick={openCommandCenter} />
      <div className="mt-4 grid min-h-0 grid-cols-1 content-start gap-1 overflow-auto">
        <CrewRow persona="ceo" state={ceoState} title="CEO" detail={ceoDetail} isOpen={isCeoOpen} isCollapsed={isCollapsed} data-feature="sidebar-ceo" onSelect={onOpenCeo} />
        {crew.map((member) => {
          const { chatId, questId } = member;
          const open = chatId !== null ? () => openGoblin(chatId) : questId !== null ? () => tiles.open({ kind: "quests", questId }) : undefined;
          return (
            <CrewRow
              key={member.id}
              data-feature="sidebar-goblin"
              persona={member.persona}
              state={member.state}
              title={member.title}
              label={crewLabel(member)}
              detail={<CrewDetail member={member} />}
              isOpen={chatId !== null && openChatIds.includes(chatId)}
              isCollapsed={isCollapsed}
              onSelect={open}
            />
          );
        })}
        {!isCollapsed && crewStatus && <StatusLine text={crewStatus} className="px-2 pt-2" />}
      </div>
      <div className="mt-auto grid gap-1">
        <NavRow icon="moon" label="Away" isCollapsed={isCollapsed} aria-pressed={mode === "away"} data-feature="sidebar-away" onClick={() => setMode(nextMode(mode))} />
        <NavRow icon="settings" label="Settings" isCollapsed={isCollapsed} data-feature="sidebar-settings" onClick={() => tiles.open({ kind: "settings" })} />
      </div>
    </aside>
  );
}
